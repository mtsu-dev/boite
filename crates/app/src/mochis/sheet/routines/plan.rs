//! A routine as a person says it: what to do, and when, from plain choices. The sentence under them says what will
//! happen. The time is that of this machine; a routine of another place keeps its own.

use super::{MONTHS, WEEK, describe};
use crate::{
    app::Order,
    form::{Field, Form, button, button_wide},
    mochis::sheet::{beside, head},
    sheet::{Look, press},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_META, Theme},
    times::local,
};
use api::{
    MochiId, Time,
    routines::{Routine, Save, SaveParams, Schedule},
};
use chrono::{Datelike, Local, NaiveDateTime, Timelike};
use egui::{Rect, Role, StrokeKind, WidgetInfo, vec2};
use serde_json::json;

const WHAT: Text = Text("What should it do?", "Que doit-il faire\u{a0}?");
const EXAMPLE: Text = Text(
    "For example: sum up the new messages and tell me what needs an answer.",
    "Par exemple\u{a0}: résume les nouveaux messages et dis-moi lesquels attendent une réponse.",
);
const WHEN: Text = Text("When?", "Quand\u{a0}?");
const WAYS: [(Way, Text); 6] = [
    (Way::Once, Text("Once", "Une fois")),
    (Way::Daily, Text("Every day", "Chaque jour")),
    (Way::Days, Text("Some days", "Certains jours")),
    (Way::Monthly, Text("Monthly", "Chaque mois")),
    (Way::Yearly, Text("Yearly", "Chaque année")),
    (Way::Interval, Text("Repeatedly", "Régulièrement")),
];
const DATE: Text = Text("Date and time", "Date et heure");
const PAST: Text =
    Text("This date has passed. Pick a time to come.", "Cette date est passée. Choisissez un moment à venir.");
const SOME_DAY: Text = Text("Pick at least one day.", "Choisissez au moins un jour.");
const EVERY: Text = Text("Every", "Toutes les");
const MONTH_DAY: Text = Text("Day of the month", "Jour du mois");
const MONTH: Text = Text("Month", "Mois");
const MISSING: Text =
    Text("Months or years without this date are skipped.", "Les mois ou années sans cette date sont ignorés.");
const AT: Text = Text("At", "À");
const CALLED: Text = Text("Name of the routine", "Nom de la routine");
const CHECK: Text = Text("Only when there is news", "Seulement s'il y a du nouveau");
const CHECK_HINT: Text = Text(
    "Boite runs this command in the mochi's folder when the routine is due. The mochi wakes only when the command prints something it did not print the time before, or fails.",
    "Boite lance cette commande dans le dossier du mochi à l'heure de la routine. Le mochi ne se réveille que si elle écrit autre chose que la fois d'avant, ou si elle échoue.",
);
const PLAN: Text = Text("Plan it", "Planifier");
const SAVE: Text = Text("Save", "Enregistrer");
const CANCEL: Text = Text("Cancel", "Annuler");
const WRITTEN: &str = "%Y-%m-%d %H:%M";
const PROMPT: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Once,
    Daily,
    Days,
    Monthly,
    Yearly,
    Interval,
}

pub struct Plan {
    mochi: MochiId,
    /// The one that it was, when it is not new.
    before: Option<Routine>,
    prompt: String,
    name: String,
    check: String,
    way: Way,
    at: String,
    time: String,
    day: u8,
    month: u8,
    days: Vec<u8>,
    every: u32,
    zone: String,
}

/// The time zone of this machine.
pub fn zone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into())
}

impl Plan {
    pub fn new(mochi: MochiId) -> Self {
        let (now, day) = (Local::now(), 24 * 3_600_000);
        let next = local(Time(Time::now().0 + day)).with_hour(9).and_then(|at| at.with_minute(0)).unwrap_or(now);
        Self {
            mochi,
            before: None,
            prompt: String::new(),
            name: String::new(),
            check: String::new(),
            way: Way::Daily,
            at: next.format(WRITTEN).to_string(),
            time: "09:00".into(),
            day: now.day() as u8,
            month: now.month() as u8,
            days: vec![1, 2, 3, 4, 5],
            every: 60,
            zone: zone(),
        }
    }

    pub fn of(routine: &Routine) -> Self {
        let mut plan = Self::new(routine.agent_id);
        plan.before = Some(routine.clone());
        (plan.prompt, plan.name) = (routine.prompt.clone(), routine.name.clone());
        plan.check = routine.check.clone().unwrap_or_default();
        let (way, clock) = match routine.schedule.clone() {
            Schedule::Once { at } => {
                plan.at = local(at).format(WRITTEN).to_string();
                (Way::Once, None)
            }
            Schedule::Interval { every_minutes } => {
                plan.every = every_minutes;
                (Way::Interval, None)
            }
            Schedule::Daily { time, timezone, days } => {
                let way = if days.is_some() { Way::Days } else { Way::Daily };
                plan.days = days.unwrap_or(plan.days);
                (way, Some((time, timezone)))
            }
            Schedule::Monthly { day, time, timezone } => {
                plan.day = day;
                (Way::Monthly, Some((time, timezone)))
            }
            Schedule::Yearly { month, day, time, timezone } => {
                (plan.month, plan.day) = (month, day);
                (Way::Yearly, Some((time, timezone)))
            }
        };
        plan.way = way;
        if let Some(clock) = clock {
            (plan.time, plan.zone) = clock;
        }
        plan
    }

    pub fn is_of(&self, routine: &Routine) -> bool {
        self.before.as_ref().is_some_and(|before| before.id == routine.id)
    }

    pub const fn is_new(&self) -> bool {
        self.before.is_none()
    }

    /// When it is to run, or why that is no time.
    fn schedule(&self) -> Result<Schedule, Text> {
        let (time, timezone) = (self.time.clone(), self.zone.clone());
        Ok(match self.way {
            Way::Once => {
                let at = NaiveDateTime::parse_from_str(&self.at, WRITTEN).map_err(|_| DATE)?;
                let at = at.and_local_timezone(Local).earliest().ok_or(DATE)?;
                if at <= Local::now() {
                    return Err(PAST);
                }
                Schedule::Once { at: Time(at.timestamp_millis()) }
            }
            Way::Daily => Schedule::Daily { time, timezone, days: None },
            Way::Days if self.days.is_empty() => return Err(SOME_DAY),
            Way::Days if self.days.len() == 7 => Schedule::Daily { time, timezone, days: None },
            Way::Days => Schedule::Daily { time, timezone, days: Some(self.days.clone()) },
            Way::Monthly => Schedule::Monthly { day: self.day, time, timezone },
            Way::Yearly => Schedule::Yearly { month: self.month, day: self.day, time, timezone },
            Way::Interval => Schedule::Interval { every_minutes: self.every },
        })
    }

    fn save(&self, schedule: Schedule, prompt: &str) -> Order {
        let first = prompt.lines().next().unwrap_or_default().chars().take(PROMPT).collect::<String>();
        let name = if self.name.trim().is_empty() { &first } else { &self.name };
        // One that ran on its only date is armed again by another; one that was paused stays so.
        let enabled = self.before.as_ref().is_none_or(|before| before.enabled || super::is_over(before));
        let check = Some(self.check.trim()).filter(|check| !check.is_empty());
        let value = json!({
            "agentId": self.mochi, "name": name, "prompt": prompt, "schedule": schedule, "enabled": enabled, "check": check,
        });
        let before = self.before.as_ref();
        Order::tell::<Save>(SaveParams {
            id: before.map(|before| before.id),
            expected_revision: before.map(|before| before.revision),
            thread_id: None,
            value: head::fields(value),
        })
    }

    fn when(&mut self, form: &mut Form) {
        let words = form.view.set.words;
        let small = Field { wide: 120.0, ..Field::default() };
        match self.way {
            Way::Once => {
                let look = Field { wide: 180.0, hint: "2027-01-31 09:00", ..small };
                self.at = form.field(words.say(DATE), "", &self.at, look).unwrap_or(self.at.clone());
            }
            Way::Interval => {
                let look = Field { unit: "minutes", ..small };
                let every = form.field(words.say(EVERY), "", &self.every.to_string(), look);
                self.every = every.and_then(|every| every.trim().parse().ok()).unwrap_or(self.every).max(1);
            }
            Way::Days => self.week(form),
            Way::Monthly | Way::Yearly => {
                let day = form.field(words.say(MONTH_DAY), words.say(MISSING), &self.day.to_string(), small);
                self.day = day.and_then(|day| day.trim().parse().ok()).unwrap_or(self.day).clamp(1, 31);
                if self.way == Way::Yearly {
                    let months = (1..=12).zip(MONTHS.map(|month| words.say(month).to_string())).collect::<Vec<_>>();
                    self.month = form.pick(words.say(MONTH), "", &months, self.month).unwrap_or(self.month);
                }
            }
            Way::Daily => {}
        }
        if !matches!(self.way, Way::Once | Way::Interval) {
            self.time = form.field(words.say(AT), "", &self.time, small).unwrap_or(self.time.clone());
        }
    }

    /// The days of a week from Monday, each on or off.
    fn week(&mut self, form: &mut Form) {
        const DAY: f32 = 52.0;
        let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
        let rect = form.line(words.say(WAYS[2].1), "", 7.0 * (DAY + 4.0));
        for (nth, day) in [1, 2, 3, 4, 5, 6, 0].into_iter().enumerate() {
            let on = self.days.contains(&day);
            let (name, short) = WEEK[usize::from(day)];
            let left = rect.left_center() + vec2(nth as f32 * (DAY + 4.0), -16.0);
            let place = Rect::from_min_size(left, vec2(DAY, 32.0));
            let ground = if on { theme.active } else { theme.surface_2 };
            form.ui.painter().rect(place, RADIUS_MD, ground, Theme::hairline(theme.edge), StrokeKind::Inside);
            let pressed =
                press(form.ui, form.ui.scope_id().with(("day", day)), place, words.say(name), Look::Bare, theme);
            pressed.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, words.say(name)));
            let ink = if on { theme.foreground } else { theme.muted };
            let said = set.line(words.say(short), Theme::text(Face::Text, TEXT_META, ink), DAY);
            form.ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
            if pressed.clicked() {
                if on { self.days.retain(|one| *one != day) } else { self.days.push(day) }
            }
        }
    }
}

/// The form in the place of the routine, until it is saved or left.
pub fn show(form: &mut Form, held: &mut Option<Plan>) {
    let Some(plan) = held else { return };
    let words = form.view.set.words;
    let what = words.say(WHAT);
    plan.prompt = form.prose(what, "", &plan.prompt, words.say(EXAMPLE)).unwrap_or(plan.prompt.clone());
    let ways = WAYS.map(|(way, name)| (way, words.say(name).to_string()));
    plan.way = form.ways(words.say(WHEN), &ways, plan.way).unwrap_or(plan.way);
    plan.when(form);
    plan.name = form.field(words.say(CALLED), "", &plan.name, Field::default()).unwrap_or(plan.name.clone());
    let look = Field { hint: "gh pr list --json number,title", wide: 340.0, ..Field::default() };
    plan.check = form.field(words.say(CHECK), words.say(CHECK_HINT), &plan.check, look).unwrap_or(plan.check.clone());
    let prompt = form.held(what).unwrap_or(&plan.prompt).trim().to_string();
    let schedule = plan.schedule();
    let said = schedule.as_ref().map_or_else(|why| words.say(*why).to_string(), |when| describe(words, when));
    let (does, cancel) = (words.say(if plan.is_new() { PLAN } else { SAVE }), words.say(CANCEL));
    let set = form.view.set;
    let wide = [button_wide(set, cancel), button_wide(set, does)];
    let places = beside(form.line(&said, "", wide.iter().sum::<f32>() + 8.0), &wide);
    let leaves = button(form.ui, set, places[0], ("routine", cancel), Look::Bare);
    let mut saved = None;
    if let (Ok(schedule), false) = (schedule, prompt.is_empty()) {
        let pressed = button(form.ui, set, places[1], ("routine", does), Look::Primary);
        saved = pressed.then(|| plan.save(schedule, &prompt));
    }
    if leaves || saved.is_some() {
        *held = None;
    }
    form.orders.extend(saved);
}
