//! Those who work for a conversation, as its card and the line over its box show them: the same words, marks, colours
//! and order in both.

use crate::{
    app::{Order, Shown},
    sheet::{Look, Setter, Sheet, Sign, meta},
    store::Store,
    team::{Member, State, cut_short},
    theme::{Face, RADIUS_SM, TEXT_META, Theme, icon},
    words::Words,
};
use api::{providers::Choice, workflows::RunStatus};
use egui::{
    Align2, Color32, Galley, Pos2, Rect, Shape, Stroke, Vec2, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};
use std::{f32::consts::PI, sync::Arc};

pub const ROW: f32 = 30.0;
/// One that says why it ended, or what it asks, does it on a second line.
const TALL: f32 = 48.0;
/// The time ends at the edge, and what is before it keeps its place whatever it reads.
pub const TIME: f32 = 66.0;
/// A row says more of an agent only when its name and what it does have this much.
const NAME: f32 = 220.0;
const DOES: f32 = 130.0;

/// What a row is laid out with. One that is `still` is on a machine that is out of reach: what it does now is not known.
#[derive(Clone, Copy)]
pub struct On<'a> {
    pub set: &'a Setter<'a>,
    pub store: &'a Store,
    pub still: bool,
}

/// How many of a wave are in each state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub all: usize,
    pub works: usize,
    pub waits: usize,
    pub done: usize,
    pub failed: usize,
    pub stopped: usize,
}

impl Tally {
    pub fn of<'a>(members: impl IntoIterator<Item = &'a Member>) -> Self {
        let mut tally = Self::default();
        for member in members {
            tally.all += 1;
            *match member.state {
                State::Works => &mut tally.works,
                State::Waits => &mut tally.waits,
                State::Done => &mut tally.done,
                State::Failed => &mut tally.failed,
                State::Stopped => &mut tally.stopped,
            } += 1;
        }
        tally
    }

    pub fn add(&mut self, other: Self) {
        self.all += other.all;
        self.works += other.works;
        self.waits += other.waits;
        self.done += other.done;
        self.failed += other.failed;
        self.stopped += other.stopped;
    }

    /// What there is to say of them: who needs the person first, then how far they are, then what went wrong.
    pub fn says(&self, words: &Words) -> Vec<(State, String)> {
        let (goes_on, mut said) = (self.works + self.waits > 0, Vec::new());
        if self.waits > 0 {
            said.push((State::Waits, words.count(State::Waits, self.waits)));
        }
        match (self.done, goes_on) {
            (0, true) if self.works > 0 => said.push((State::Works, words.count(State::Works, self.works))),
            (0, _) => {}
            (done, true) => said.push((State::Done, words.done_of(done, self.all))),
            (done, false) => said.push((State::Done, words.count(State::Done, done))),
        }
        for (state, count) in [(State::Failed, self.failed), (State::Stopped, self.stopped)] {
            if count > 0 {
                said.push((state, words.count(state, count)));
            }
        }
        said
    }
}

/// How what is said of a state is set.
pub fn format(theme: &Theme, state: State) -> TextFormat {
    match state {
        State::Works | State::Stopped => Theme::text(Face::Text, TEXT_META, theme.muted),
        State::Waits => Theme::text(Face::Title, TEXT_META, theme.live),
        State::Done => Theme::text(Face::Title, TEXT_META, theme.success),
        State::Failed => Theme::text(Face::Title, TEXT_META, theme.danger),
    }
}

/// Words in several inks on one line, which end where the room does.
pub fn inks(set: &Setter, parts: impl IntoIterator<Item = (String, TextFormat)>, room: f32) -> Arc<Galley> {
    let mut job = LayoutJob { wrap: TextWrapping::truncate_at_width(room.max(0.0)), ..LayoutJob::default() };
    parts.into_iter().for_each(|(said, format)| job.append(&said, 0.0, format));
    set.job(job)
}

/// The agents they run on, each one once.
pub fn providers<'a>(members: impl IntoIterator<Item = &'a Member>) -> Vec<&'a str> {
    let mut all = Vec::new();
    for member in members {
        if !all.contains(&&*member.provider) {
            all.push(&*member.provider);
        }
    }
    all
}

pub fn sign(store: &Store, provider: &str) -> Sign {
    Sign::Agent(provider.into(), store.agent(provider).into())
}

/// What one does now, or how it ended, and on which machine when it is another one.
pub fn does(words: &Words, member: &Member) -> String {
    let does = match member.state {
        State::Works => words.doing(member.doing.as_ref()),
        state => words.stands(state).into(),
    };
    member.machine.as_ref().map_or_else(|| does.clone(), |machine| format!("{does} · {machine}"))
}

/// What one asks, or why it ended without a result.
pub fn reason(words: &Words, member: &Member) -> Option<String> {
    let said = || Some(words.kept(&member.said)).filter(|said| !said.is_empty());
    match (member.state, &member.cut) {
        (State::Waits | State::Failed, _) => said(),
        (State::Stopped, Some((what, why))) => Some(cut_short(words, what, *why)),
        _ => None,
    }
}

/// The model and the effort of one, by the names a person chose them by.
pub fn runs_on(
    store: &Store,
    words: &Words,
    provider: &str,
    (model, effort): (Option<&str>, Option<&str>),
) -> (Option<String>, Option<String>) {
    let models = store.provider(provider).map_or(&[][..], |provider| &provider.models);
    let is_it = |id: &str| models.iter().find(|model| model.id == id || model.aliases.iter().any(|one| one.id == id));
    let known = match model {
        Some(id) => is_it(id),
        None => models.iter().find(|model| model.default),
    };
    let efforts = known.and_then(|model| model.effort.as_ref());
    let effort = effort.or_else(|| efforts?.default.as_deref());
    let level = effort.map(|id| {
        let level = efforts.and_then(|efforts| efforts.levels.iter().find(|level| level.id == id));
        // The list of the models may not be there yet, or not know this one: most levels have a name all the same.
        let named = Choice { id: id.into(), label: id.into(), description: None };
        words.level(level.unwrap_or(&named)).to_owned()
    });
    // A list that only repeats what identifies it names nothing.
    let known = known.map(|known| &known.name).filter(|name| model != Some(&***name));
    (known.cloned().or_else(|| model.map(named)), level)
}

/// The name of a model that no list has: those of Claude are read out of what identifies them (`claude-opus-4-8` is
/// Opus 4.8), and any other stays as it is.
fn named(id: &str) -> String {
    /// What a gateway writes before it, for the model of somebody else.
    const ROUTES: [&str; 10] =
        ["claude", "anthropic", "codex", "openai", "chatgpt", "gemini", "google", "xai", "grok", "muse"];
    let own = match id.split_once('/') {
        Some((route, own)) if ROUTES.contains(&&*route.to_lowercase()) => own,
        _ => id,
    };
    let read = || {
        let is_number = |part: &str| !part.is_empty() && part.bytes().all(|one| one.is_ascii_digit());
        let mut parts = own.strip_prefix("claude-")?.split('-');
        let family = parts.next().filter(|part| part.bytes().all(|one| one.is_ascii_lowercase()))?;
        let major = parts.next().filter(|part| is_number(part))?;
        let rest: Vec<_> = parts.collect();
        if !rest.iter().all(|part| is_number(part)) {
            return None;
        }
        let version = match rest[..] {
            [] => major.to_owned(),
            [day] if day.len() == 8 => major.to_owned(),
            [minor] if minor.len() <= 2 => format!("{major}.{minor}"),
            [minor, day] if minor.len() <= 2 && day.len() == 8 => format!("{major}.{minor}"),
            _ => return None,
        };
        let mut letters = family.chars();
        let first = letters.next()?.to_ascii_uppercase();
        Some(format!("{first}{} {version}", letters.as_str()))
    };
    read().unwrap_or_else(|| id.to_owned())
}

/// How one stands, in a mark of 8 that fits beside a word or in the corner of a logo. Work is an arc that stays still
/// there: what turns is elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Works,
    Queued,
    Waits,
    Paused,
    Done,
    Failed,
    Stopped,
}

impl Tone {
    pub const fn of(status: RunStatus) -> Self {
        match status {
            RunStatus::Running => Self::Works,
            RunStatus::Paused => Self::Paused,
            RunStatus::Done => Self::Done,
            RunStatus::Failed => Self::Failed,
            RunStatus::Stopped => Self::Stopped,
        }
    }
}

pub fn tone(theme: &Theme, sheet: &mut Sheet, at: Pos2, tone: Tone) {
    let ink = match tone {
        Tone::Works => theme.accent_text,
        Tone::Waits => theme.live,
        Tone::Done => theme.success,
        Tone::Failed => theme.danger,
        Tone::Queued | Tone::Paused | Tone::Stopped => theme.muted,
    };
    let line = Stroke::new(1.5, ink);
    sheet.shape(match tone {
        Tone::Works | Tone::Queued => {
            let arc = (0..=16).map(|step| at + 3.25 * Vec2::angled(step as f32 / 16.0 * 1.5 * PI));
            Shape::line(arc.collect(), line)
        }
        Tone::Paused => Shape::circle_stroke(at, 3.25, line),
        Tone::Waits | Tone::Done | Tone::Failed | Tone::Stopped => Shape::circle_filled(at, 4.0, ink),
    });
}

/// How long one has been at it, or was.
pub fn time(on: &On, sheet: &mut Sheet, right: Pos2, member: &Member) {
    match (member.from, member.to) {
        _ if on.still && member.goes_on() => {}
        (Some(from), None) if member.goes_on() => sheet.clock(on.set, Align2::RIGHT_CENTER, right, from, false),
        (Some(from), Some(to)) => {
            let time = on.set.words.lasted((to.0 - from.0) as f32 / 1000.0);
            sheet.mark(Align2::RIGHT_CENTER, right, meta(on.set, time, on.set.theme.muted));
        }
        _ => {}
    }
}

/// The mark of a state, which says it under the pointer.
pub fn mark(on: &On, sheet: &mut Sheet, state: State, at: Pos2) {
    let theme = on.set.theme;
    match state {
        State::Works if on.still => {
            sheet.mark(Align2::CENTER_CENTER, at, on.set.icon(icon::CIRCLE_DASHED, 12.0, theme.muted));
        }
        State::Works => sheet.spin(at),
        State::Waits => sheet.fill(Rect::from_center_size(at, vec2(7.0, 7.0)), 4, theme.live, Color32::TRANSPARENT),
        State::Done => sheet.mark(Align2::CENTER_CENTER, at, on.set.icon(icon::CHECK, 12.0, theme.success)),
        State::Failed => sheet.mark(Align2::CENTER_CENTER, at, on.set.icon(icon::ALERT, 14.0, theme.danger)),
        State::Stopped => sheet.mark(Align2::CENTER_CENTER, at, on.set.icon(icon::SQUARE, 9.0, theme.subtle)),
    }
}

/// Where a press on one leads: its conversation, unless that is on another machine.
pub fn opens(member: &Member) -> Option<Order> {
    member.machine.is_none().then_some(Order::Show(Shown::Thread(member.thread)))
}

/// A button over all of `place`, named by who it is about and how that goes, or only the name when it leads nowhere.
/// What may be cut in the place is told whole under the pointer.
pub fn press(sheet: &mut Sheet, place: Rect, (name, goes): (&str, &str), told: &[Option<&str>], order: Option<Order>) {
    let told: Vec<_> = told.iter().flatten().copied().filter(|line| !line.is_empty()).collect();
    let name = format!("{name}: {goes}");
    match order {
        Some(order) => {
            sheet.press(place, name, Look::Bare, order);
            sheet.hint(&told.join("\n"));
        }
        None => sheet.told(place, [&*name].into_iter().chain(told).collect::<Vec<_>>().join("\n"), true),
    }
}

pub fn tall(words: &Words, member: &Member) -> f32 {
    if reason(words, member).is_some() { TALL } else { ROW }
}

/// One of them: its agent, the name it goes by there and what it does now, on what it runs, how it stands and since when.
pub fn row(on: &On, sheet: &mut Sheet, (member, called): (&Member, &str), place: Rect, order: Option<Order>) {
    let (set, words, theme) = (on.set, on.set.words, on.set.theme);
    let middle = place.top() + ROW / 2.0;
    let (does, reason) = (does(words, member), reason(words, member));
    let chosen = (member.model.as_deref(), member.effort.as_deref());
    let (model, effort) = runs_on(on.store, words, &member.provider, chosen);
    let on_what = [model.as_deref(), effort.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    press(sheet, place, (called, &does), &[reason.as_deref(), Some(&on_what)], order);
    sheet.sign(pos2(place.left() + 18.0, middle), sign(on.store, &member.provider));
    let right = place.right() - 8.0;
    time(on, sheet, pos2(right, middle), member);
    mark(on, sheet, member.state, pos2(right - TIME - 8.0, middle));

    let (left, mut end) = (place.left() + 36.0, right - TIME - 24.0);
    let ink = if member.goes_on() { theme.foreground } else { theme.muted };
    let name = Theme::text(Face::Text, TEXT_META, ink);
    let long = set.line(called, name.clone(), f32::INFINITY).size().x;
    // What ended is told by its mark.
    let does = if member.goes_on() || member.machine.is_some() { does } else { String::new() };
    let least = long.min(NAME) + if does.is_empty() { 0.0 } else { DOES };
    let model = model.map(|model| meta(set, model, theme.subtle));
    let effort = effort.map(|effort| meta(set, effort, theme.muted));
    let wide = model.as_ref().map_or(0.0, |model| model.size().x + 12.0);
    if let Some(effort) = effort.filter(|effort| end - left - wide - effort.size().x - 20.0 > least) {
        let chip = Rect::from_min_max(pos2(end - effort.size().x - 12.0, middle - 10.0), pos2(end, middle + 10.0));
        sheet.fill(chip, RADIUS_SM, theme.surface_3, Color32::TRANSPARENT);
        sheet.mark(Align2::CENTER_CENTER, chip.center(), effort);
        end = chip.left() - 8.0;
    }
    if let Some(model) = model.filter(|_| end - left - wide > least) {
        sheet.mark(Align2::RIGHT_CENTER, pos2(end, middle), model);
        end -= wide;
    }
    let room = (end - left).max(0.0);
    let name = set.line(called, name, if does.is_empty() { room } else { room.min((room - DOES).max(room * 0.5)) });
    let after = left + name.size().x + 10.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), name);
    if !does.is_empty() {
        let format = format(theme, if member.state == State::Waits { State::Waits } else { State::Works });
        sheet.mark(Align2::LEFT_CENTER, pos2(after, middle), set.line(does, format, (end - after).max(0.0)));
    }
    if let Some(reason) = reason {
        let ink = if member.state == State::Failed { theme.danger } else { theme.muted };
        let said = set.line(reason, Theme::text(Face::Text, TEXT_META, ink), place.right() - left - 8.0);
        sheet.mark(Align2::LEFT_CENTER, pos2(left, middle + 18.0), said);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::ThreadId;

    fn wave(states: &[State]) -> Vec<Member> {
        let one = |state: &State| Member { state: *state, ..Member::named(ThreadId::new(), "One") };
        states.iter().map(one).collect()
    }

    #[test]
    fn who_needs_the_person_is_said_first_then_how_far_they_are() {
        use State::{Done, Failed, Stopped, Waits, Works};
        let words = Words::of("en");
        let says = |states: &[State]| {
            let said = Tally::of(&wave(states)).says(words).into_iter().map(|(_, said)| said);
            said.collect::<Vec<_>>().join(", ")
        };
        assert_eq!(says(&[Works, Works]), "2 working");
        assert_eq!(says(&[Works, Waits, Done, Done, Works]), "1 needs you, 2 of 5 done");
        assert_eq!(says(&[Done, Done, Failed, Stopped]), "2 done, 1 failed, 1 stopped");
        assert_eq!(says(&[Waits]), "1 needs you");
    }

    #[test]
    fn a_model_that_no_list_has_is_named_as_people_say_it() {
        assert_eq!(named("claude-opus-5-6"), "Opus 5.6");
        assert_eq!(named("anthropic/claude-sonnet-5-20270102"), "Sonnet 5");
        assert_eq!(named("claude-haiku-4-5-20251001"), "Haiku 4.5");
        for id in ["gpt-6", "claude-opus", "claude-next-one", "other/claude-opus-5-6"] {
            assert_eq!(named(id), id);
        }
    }

    #[test]
    fn the_mark_of_an_agent_is_shown_once() {
        let mut all = wave(&[State::Works; 5]);
        assert_eq!(providers(&all), ["echo"]);
        all[3].provider = "codex".into();
        assert_eq!(providers(&all), ["echo", "codex"]);
    }
}
