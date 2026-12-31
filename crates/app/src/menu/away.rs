//! The ways to have a conversation out of the list, from the lightest, and the moment that one put off comes back at.

use super::{aside, further, grave, item, line, told};
use crate::{
    app::{Order, View},
    folders::{HIGH, end, ends, room, whole},
    form::named,
    pages::archived::DELETED,
    sheet::{Look, Setter},
    store::Store,
    texts::{ARCHIVE, CANCEL, DATE, DELETE, HIDE, MARK_DONE, RESTORE, Text, UNTIL_RESTORED},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
    times::local,
    undo,
    words::Words,
};
use api::{
    ThreadId, Time,
    threads::{Archive, Pin, PinParams, Snooze, SnoozeParams, Thread},
};
use chrono::{DateTime, Datelike, Days, Local, NaiveDateTime, NaiveTime, Weekday};
use egui::{Frame, Id, Key, Margin, Rect, Response, Sense, StrokeKind, TextEdit, Ui, vec2};

const DELETE_NAMED: Text = Text("Delete \"{}\"", "Supprimer « {} »");
pub const SNOOZE: Text = Text("Hide until later", "Masquer jusqu'à plus tard");
pub const SHOW_NOW: Text = Text("Show now", "Afficher maintenant");
const IN_AN_HOUR: Text = Text("In an hour", "Dans une heure");
const THIS_EVENING: Text = Text("This evening", "Ce soir");
const TOMORROW: Text = Text("Tomorrow morning", "Demain matin");
const NEXT_WEEK: Text = Text("Next week", "La semaine prochaine");
const SOME_DAY: Text = Text("Pick a date and time", "Choisir une date et une heure");
const UNTIL: Text = Text("Hide until", "Masquer jusqu'à");
const REFUSED: Text =
    Text("Pick a time in the future, within a year.", "Choisissez un moment à venir, dans moins d'un an.");
const DONE: Text = Text("Done · Deleted after {} days", "Terminés · Suppression après {} jours");
const DONE_DAY: Text = Text("Done · Deleted after 1 day", "Terminés · Suppression après 1 jour");
const DONE_FOR_GOOD: Text = Text("Done · Never deleted by itself", "Terminés · Sans suppression automatique");
const PURGED: Text = Text("Purged after {} days", "Purge après {} jours");
const PURGED_DAY: Text = Text("Purged after 1 day", "Purge après 1 jour");
const AT_WORK: Text = Text("Still working", "Encore au travail");
const OFFLINE: Text = Text("Not connected", "Non connecté");
const ON_ITS_WAY: Text = Text("Moving", "En déplacement");
const YEAR: i64 = 365 * 24 * 3_600_000;
/// How a moment is written, here and in the routines.
const WRITTEN: &str = "%Y-%m-%d %H:%M";
/// How wide the window that asks for a moment is, and how high.
const SIZE: egui::Vec2 = vec2(348.0, 196.0);

/// Keeps it at the top of its project, or not any more.
pub(super) fn pin(ui: &mut Ui, set: &Setter, thread: &Thread, orders: &mut Vec<Order>) {
    let (mark, does) = if thread.pinned { (icon::PIN_OFF, super::UNPIN) } else { (icon::PIN, super::PIN) };
    if !thread.archived && item(ui, set, mark, set.words.say(does)) {
        orders.push(Order::tell::<Pin>(PinParams { thread_id: thread.id, pinned: Some(!thread.pinned) }));
    }
}

/// Why it cannot be marked done, if so.
fn blocks(view: &View, thread: &Thread) -> Option<Text> {
    let state = crate::order::state(thread).0;
    if !view.store.connected {
        Some(OFFLINE)
    } else if thread.pending_move.is_some() {
        Some(ON_ITS_WAY)
    } else {
        (state.is_busy() || state == crate::order::State::Waits).then_some(AT_WORK)
    }
}

/// Where one that is done goes, and for how long.
pub fn kept(view: &View) -> String {
    let words = view.set.words;
    let kept = words.after(days(view.store, "threadDoneRetentionDays", 30), DONE, DONE_DAY);
    kept.unwrap_or_else(|| words.say(DONE_FOR_GOOD).into())
}

/// Puts it off, marks it done or archives it, or brings back one that was archived.
pub(super) fn put_away(ui: &mut Ui, view: &View, (thread, right): (&Thread, bool), orders: &mut Vec<Order>) {
    let (set, words, thread_id) = (view.set, view.set.words, thread.id);
    if thread.archived {
        if item(ui, set, icon::ARCHIVE, words.say(RESTORE)) {
            orders.push(Order::tell::<Archive>(undo::restored(thread_id)));
        }
        return;
    }
    if let Some(until) = crate::order::asleep_until(thread, Time::now()) {
        if told(ui, set, icon::ALARM, words.say(SHOW_NOW), &words.back(until)) {
            orders.push(snooze(thread_id, None));
        }
    } else {
        put_off(ui, set, thread_id, orders);
    }
    // Put away, one that is kept nowhere is erased: Delete says so, and asks.
    if thread.incognito {
        return;
    }
    let kept = kept(view);
    let why = blocks(view, thread).map(|why| words.say(why));
    ui.add_enabled_ui(why.is_none(), |ui| {
        if aside(ui, set, icon::CIRCLE_CHECK, words.say(MARK_DONE), (why.unwrap_or(&kept), right)) {
            orders.push(undo::put_away(view, thread, true));
        }
    });
    if aside(ui, set, icon::ARCHIVE, words.say(ARCHIVE), (words.say(UNTIL_RESTORED), right)) {
        orders.push(undo::put_away(view, thread, false));
    }
}

/// The line that opens the moments a conversation can come back at.
fn put_off(ui: &mut Ui, set: &Setter, thread: ThreadId, orders: &mut Vec<Order>) {
    let later = line(ui, set, Some(icon::ALARM), set.words.say(SNOOZE), Some(icon::CHEVRON_RIGHT));
    further(ui, set, &later, |ui| moments(ui, set, thread, orders));
}

/// The same under the button of a row.
pub fn put_off_under(set: &Setter, button: &Response, thread: ThreadId, orders: &mut Vec<Order>) {
    super::under(button, |ui| moments(ui, set, thread, orders));
}

fn moments(ui: &mut Ui, set: &Setter, thread: ThreadId, orders: &mut Vec<Order>) {
    for (name, until) in later_than(Local::now()) {
        if item(ui, set, icon::CLOCK, set.words.say(name)) {
            orders.push(snooze(thread, Some(until)));
        }
    }
    if item(ui, set, icon::ALARM, set.words.say(SOME_DAY)) {
        orders.push(Order::Later(thread));
    }
}

fn snooze(thread_id: ThreadId, until: Option<Time>) -> Order {
    Order::tell::<Snooze>(SnoozeParams { thread_id, until })
}

/// Goes for good once its time is over, and is asked for twice.
pub(super) fn delete(ui: &mut Ui, view: &View, (thread, right): (&Thread, bool), orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    let purged = words.after(days(view.store, "threadDeletionRetentionDays", 30), PURGED, PURGED_DAY);
    let purged = purged.map(|purged| format!("{} · {purged}", words.say(DELETED)));
    let delete = grave(ui, set, words.say(DELETE), (purged.as_deref(), right));
    further(ui, set, &delete, |ui| {
        if item(ui, set, icon::TRASH, &words.fill(DELETE_NAMED, &thread.title)) {
            orders.push(undo::delete(view, thread));
        }
    });
}

/// How many days the core keeps something.
pub fn days(store: &Store, key: &str, usual: u64) -> u64 {
    store.settings.get(key).and_then(serde_json::Value::as_u64).unwrap_or(usual)
}

impl Words {
    /// What comes after that many days, or nothing when it never does.
    fn after(&self, days: u64, many: Text, one: Text) -> Option<String> {
        (days > 0).then(|| if days == 1 { self.say(one).into() } else { self.fill(many, days) })
    }
}

/// The moments a conversation can be put off to. This evening is no choice once it is less than an hour away.
fn later_than(now: DateTime<Local>) -> Vec<(Text, Time)> {
    let at = |days: u64, hour: u32| {
        let day = now.date_naive().checked_add_days(Days::new(days))?;
        let moment = day.and_time(NaiveTime::from_hms_opt(hour, 0, 0)?).and_local_timezone(Local).earliest()?;
        Some(Time(moment.timestamp_millis()))
    };
    let hour = Time(now.timestamp_millis() + 3_600_000);
    let monday = 7 - u64::from(now.weekday().days_since(Weekday::Mon));
    [
        (IN_AN_HOUR, Some(hour)),
        (THIS_EVENING, at(0, 18).filter(|evening| evening.0 > hour.0)),
        (TOMORROW, at(1, 9)),
        (NEXT_WEEK, at(monday, 9)),
    ]
    .into_iter()
    .filter_map(|(name, at)| Some((name, at?)))
    .collect()
}

/// The window that asks when a conversation comes back, when no moment of the menu fits.
pub struct Later {
    thread: ThreadId,
    written: String,
    begun: bool,
}

impl Later {
    /// It begins at tomorrow morning, the most chosen.
    pub fn of(thread: ThreadId) -> Self {
        let morning = later_than(Local::now()).into_iter().find(|(name, _)| *name == TOMORROW);
        let written = morning.map(|(_, at)| local(at).format(WRITTEN).to_string()).unwrap_or_default();
        Self { thread, written, begun: false }
    }

    /// The moment that is written, when a conversation can be put off to it.
    fn until(&self, now: Time) -> Option<Time> {
        let at = NaiveDateTime::parse_from_str(self.written.trim(), WRITTEN).ok()?;
        let at = at.and_local_timezone(Local).earliest()?.timestamp_millis();
        (at > now.0 && at <= now.0 + YEAR).then_some(Time(at))
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let Some(thread) = view.store.thread(self.thread) else {
            return false;
        };
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(16)).fill(theme.overlay());
        let shown = whole(ui, Id::unique("later"), frame, |ui| {
            let wide = SIZE.x.min(room(ui.ctx()).x);
            let names = [HIDE, CANCEL].map(|name| words.say(name));
            let (places, tall) = ends(set, &names, wide);
            let (says, ink) = match self.until(Time::now()) {
                Some(until) => (words.back(until), theme.muted),
                None => (words.say(REFUSED).into(), theme.danger),
            };
            let says = set.text(says, Theme::text(Face::Text, TEXT_META, ink), wide);
            let one = says.rows.first().map_or(0.0, |row| row.height());
            let size = vec2(wide, SIZE.y + tall - HIGH + says.size().y - one);
            let area = ui.allocate_response(size, Sense::hover()).rect;
            let write = |ui: &Ui, text: &str, face, size, ink, top: f32| {
                let text = set.line(text, Theme::text(face, size, ink), area.width());
                ui.painter().galley(area.left_top() + vec2(0.0, top), text, ink);
            };
            write(ui, words.say(UNTIL), Face::Title, TEXT_BODY, theme.foreground, 0.0);
            write(ui, &thread.title, Face::Text, TEXT_META, theme.muted, 24.0);
            write(ui, words.say(DATE), Face::Text, TEXT_META, theme.foreground, 56.0);
            let place = Rect::from_min_size(area.left_top() + vec2(0.0, 78.0), vec2(area.width(), 38.0));
            ui.painter().rect(place, RADIUS_MD, theme.background, Theme::hairline(theme.edge), StrokeKind::Inside);
            let edit = TextEdit::singleline(&mut self.written).id(Id::unique("later at")).frame(Frame::NONE);
            let edit = edit.margin(Margin::ZERO).text_color(theme.foreground).desired_width(place.width() - 24.0);
            let field = ui.place(place.shrink2(vec2(12.0, 9.0)), edit);
            field.widget_info(|| named(words.say(DATE), &self.written));
            if !std::mem::replace(&mut self.begun, true) {
                field.request_focus();
            }
            ui.painter().galley(area.left_top() + vec2(0.0, 124.0), says, ink);
            let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            let pressed = end(ui, set, area.right_bottom(), names[0], Look::Primary).1;
            // What was written in this very frame counts.
            if let Some(until) = self.until(Time::now()).filter(|_| entered || pressed) {
                orders.push(snooze(self.thread, Some(until)));
                return true;
            }
            if entered {
                field.request_focus();
            }
            end(ui, set, area.right_bottom() + places[1], names[1], Look::Bare).1
        });
        !(shown.inner || shown.should_close())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_to_come_within_a_year() {
        let now = Time::now();
        let of = |written: &str| Later { thread: ThreadId::new(), written: written.into(), begun: true }.until(now);
        let at = |hours: i64| local(Time(now.0 + hours * 3_600_000)).format(WRITTEN).to_string();
        assert!(of(&at(2)).is_some());
        assert_eq!([of(&at(-2)), of(&at(24 * 400)), of("tomorrow")], [None; 3]);
        assert!(Later::of(ThreadId::new()).until(now).is_some(), "it can be hidden as it begins");
    }
}
