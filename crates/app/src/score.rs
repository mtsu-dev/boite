//! The score of a team: a line for each subagent, all on one clock, where one place is one slice of time. It is a few thin
//! lines under the turn that gave the work, and opens at the foot of the page with their names and their words.

use crate::{
    app::{Order, Shown},
    sheet::{Look, Setter, icon_button, meta, press},
    strip::Stage,
    team::{Member, State, Team},
    texts::{FAILED, STOPPED, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    wave::{self, Bar, End, Scale, Step, TURN},
    work::{Course, Work},
};
use api::Time;
use egui::{
    Color32, CornerRadius, Galley, Id, LayerId, Pos2, Rect, ScrollArea, Sense, StrokeKind, Ui, UiBuilder, pos2,
    text::LayoutJob, vec2,
};
use std::{sync::Arc, time::Duration};

const OPEN_SCORE: Text = Text("Open the score", "Ouvrir la partition");
const CLOSE_SCORE: Text = Text("Close the score", "Fermer la partition");
const NOT_BEGUN: Text = Text("Not started", "Pas commencé");

/// More than this many agents have thinner lines, and in the conversation only those that are not done have one.
const MANY: usize = 10;
/// The widest it is in a conversation.
const WIDE: f32 = 520.0;
const LINE: f32 = 28.0;
const BELOW: f32 = 18.0;
/// From the wave of the turn to its thin lines, and from these to the words.
const APART: f32 = 9.0;
const WORDS: f32 = 6.0;
/// The hours over the opened score, and what is around it.
const HOURS: f32 = 36.0;
const EDGE: f32 = 20.0;
/// What each of them does shows beside its line from this width on, in this much of it.
const TOLD: f32 = 700.0;
const TELLS: f32 = 290.0;

/// How high the row of an agent is, and the marks in it.
const fn thin(many: bool) -> (f32, Scale) {
    let (row, height) = if many { (22.0, 12.0) } else { (11.0, 8.0) };
    (row, Scale { height, ..TURN })
}

const fn thick(many: bool) -> (f32, Scale) {
    let (row, height) = if many { (20.0, 14.0) } else { (36.0, 26.0) };
    (row, Scale { height, ..TURN })
}

#[derive(Default)]
pub struct Score {
    pub open: bool,
    /// What the lines were read from: the team, and the second it was.
    known: (u64, i64),
    lines: Vec<Line>,
    /// How long the team has been at it.
    seconds: f32,
    folded: Drawn,
    opened: Drawn,
}

/// What one agent did, in seconds since the turn that gave it work.
struct Line {
    from: f32,
    to: f32,
    steps: Vec<Step>,
}

/// The marks of each line as they were last laid out, and for how many seconds a place.
#[derive(Default)]
struct Drawn {
    known: Option<(u64, i64)>,
    slice: f32,
    bars: Vec<Vec<Bar>>,
}

impl Drawn {
    fn lay(&mut self, known: (u64, i64), slice: f32, scale: Scale, lines: &[Line]) {
        if self.known != Some(known) || self.slice != slice {
            let bars = lines.iter().map(|line| wave::clocked(&line.steps, slice, scale)).collect();
            *self = Self { known: Some(known), slice, bars };
        }
    }
}

impl Score {
    /// Follows what they did since the last time.
    fn read(&mut self, team: &Team) {
        let now = Time::now();
        let works = team.members.iter().any(|member| matches!(member.state, State::Works | State::Waits));
        let known = (team.revision, if works { (now.0 - team.from.0) / 1000 } else { 0 });
        if self.known == known && self.lines.len() == team.members.len() {
            return;
        }
        self.known = known;
        self.lines = team.members.iter().map(|member| Line::of(team, member, now)).collect();
        let last = self.lines.iter().map(|line| line.to).fold(1.0, f32::max);
        self.seconds = if works { last.max((now.0 - team.from.0) as f32 / 1000.0) } else { last };
    }

    /// How high it is under the messages before it.
    pub fn height(&mut self, team: &Team) -> f32 {
        self.read(team);
        if self.open { LINE + BELOW } else { LINE + APART + self.rows(team) + WORDS + LINE + BELOW }
    }

    fn rows(&self, team: &Team) -> f32 {
        shown(team).len() as f32 * thin(team.members.len() > MANY).0
    }

    /// In the conversation: the wave of the turn, a thin line for each of them, and how many there are.
    pub fn fold(&mut self, on: &Stage, lead: &[Step], team: &Team, orders: &mut Vec<Order>) {
        let Stage { ui, set, at, width, .. } = *on;
        let many = team.members.len() > MANY;
        let mut words = at - vec2(8.0, 0.0);
        if !self.open {
            let most = wave::reach(self.seconds).min(WIDE).min(width);
            let slice = wave::slice(self.seconds, ((most + TURN.gap) / TURN.pitch()) as usize);
            let (row, scale) = thin(many);
            self.folded.lay(self.known, slice, scale, &self.lines);
            let shown = shown(team);
            let place = Rect::from_min_size(at + vec2(0.0, LINE + APART), vec2(most, self.rows(team)));
            let whole = Rect::from_min_max(at, place.max);
            let over = ui.interact(whole, on.id().with("score"), Sense::click());
            let works = lead.last().is_some_and(|step| step.end == End::Open);
            let look = wave::Look { lit: f32::from(u8::from(works || over.hovered())), step: None, still: true };
            let lead = wave::clocked(lead, slice, TURN);
            wave::paint(ui.painter(), set.theme, Rect::from_min_size(at, vec2(most, LINE)), &lead, look);
            let pointed = over.hover_pos().filter(|to| place.contains(*to));
            let pointed =
                pointed.map(|to| (((to.y - place.top()) / row) as usize, ((to.x - at.x) / TURN.pitch()) as usize));
            for (nth, index) in shown.iter().enumerate() {
                let line = Rect::from_min_size(place.min + vec2(0.0, nth as f32 * row), vec2(most, row));
                let lit = pointed.is_some_and(|(row, _)| row == nth);
                if lit && !many {
                    ui.painter().rect_filled(line, row / 2.0, set.theme.active);
                }
                self.folded.paint(ui, set, line, *index, team, lit);
                if many {
                    let name = meta(set, &team.members[*index].name, set.theme.foreground);
                    let beside = self.seconds / slice * TURN.pitch() + 14.0;
                    ui.painter().galley(
                        pos2(at.x + beside, line.center().y - name.size().y / 2.0),
                        name,
                        Color32::PLACEHOLDER,
                    );
                }
            }
            if let Some((nth, column)) = pointed.filter(|(nth, _)| *nth < shown.len()) {
                let below = pos2(place.left() + column as f32 * TURN.pitch(), place.bottom() + 8.0);
                self.peek(set, team, shown[nth], column as f32 * slice, below, at.x + width);
            }
            if over.clicked() {
                orders.push(Order::Score);
            }
            words = pos2(at.x - 8.0, place.bottom() + WORDS);
        }
        self.sentence(on, words, team, orders);
        wake(ui, team);
    }

    fn sentence(&self, on: &Stage, at: Pos2, team: &Team, orders: &mut Vec<Order>) {
        let Stage { ui, set, .. } = *on;
        let text = |ink| Theme::text(Face::Text, TEXT_BODY, ink);
        let mut job = LayoutJob::default();
        let said = set.words.team(team.members.len(), team.count(State::Works), team.count(State::Waits));
        job.append(&said, 0.0, text(set.theme.foreground));
        job.append(&set.words.lasted(self.seconds), 12.0, text(set.theme.suggestion));
        let words = set.job(job);
        let chip = Rect::from_min_size(at, vec2(words.size().x + 40.0, LINE));
        let (name, sign) = if self.open {
            (set.words.say(CLOSE_SCORE), icon::CHEVRON_UP)
        } else {
            (set.words.say(OPEN_SCORE), icon::CHEVRON_DOWN)
        };
        let pressed =
            press(ui, on.id().with("team"), chip, &format!("{}, {name}", words.text()), Look::Bare, set.theme);
        put(ui, pos2(chip.left() + 8.0, chip.center().y), words);
        put(ui, pos2(chip.right() - 20.0, chip.center().y), set.icon(sign, 14.0, set.theme.suggestion));
        if pressed.clicked() {
            orders.push(Order::Score);
        }
        pressed.on_hover_text(name);
    }

    /// What one of them did then, beside the pointer.
    fn peek(&self, set: &Setter, team: &Team, index: usize, at: f32, below: Pos2, right: f32) {
        let member = &team.members[index];
        let name = set.line(&member.name, Theme::text(Face::Text, TEXT_BODY, set.theme.foreground), 300.0);
        let time = meta(set, set.words.since(at), set.theme.suggestion);
        let word = self.word(set, member, index, Some(at), 340.0);
        let size = vec2((name.size().x + time.size().x + 44.0).max(word.size().x + 26.0).max(240.0), 64.0);
        let left = (below.x - size.x / 2.0).min(right - size.x).max(right - WIDE.max(size.x) - 300.0);
        let rect = Rect::from_min_size(pos2(left, below.y), size);
        let painter = set.ctx.layer_painter(LayerId::new(egui::Order::Tooltip, Id::unique("moment")));
        painter.add(set.theme.shadow().as_shape(rect, RADIUS_LG));
        painter.rect(rect, RADIUS_LG, set.theme.surface_2, Theme::hairline(set.theme.edge), StrokeKind::Inside);
        let (left, first) = (rect.left() + 13.0, rect.top() + 21.0);
        painter.galley(pos2(left, first - name.size().y / 2.0), name, Color32::PLACEHOLDER);
        let right = rect.right() - 13.0 - time.size().x;
        painter.galley(pos2(right, first - time.size().y / 2.0), time, Color32::PLACEHOLDER);
        painter.galley(pos2(left, rect.top() + 43.0 - word.size().y / 2.0), word, Color32::PLACEHOLDER);
    }

    /// What one of them did at a moment, or how it is now.
    fn word(&self, set: &Setter, member: &Member, index: usize, at: Option<f32>, width: f32) -> Arc<Galley> {
        let (line, words) = (&self.lines[index], set.words);
        let quiet = |text: &str| set.line(text, Theme::text(Face::Text, TEXT_BODY, set.theme.suggestion), width);
        let said = |text: &str| set.line(text, Theme::text(Face::Text, TEXT_BODY, set.theme.foreground), width);
        let does = |step: Option<&Step>| step.map(|step| words.verb(step.kind, None, step.end != End::Open));
        match at {
            Some(at) if at < line.from => quiet(words.say(NOT_BEGUN)),
            Some(at) if at < line.to => {
                let step = line.steps.iter().rfind(|step| step.start <= at && at <= step.start + step.seconds + 1.0);
                said(does(step).unwrap_or_default())
            }
            _ => match member.state {
                State::Done => quiet(&words.done_in(line.to - line.from)),
                State::Stopped => quiet(words.say(STOPPED)),
                State::Failed => {
                    said(&if member.said.is_empty() { words.say(FAILED).into() } else { words.kept(&member.said) })
                }
                State::Waits => said(&format!("{}, {}", words.verb(wave::Kind::Wait, None, false), member.said)),
                State::Works => said(does(line.steps.last()).unwrap_or_default()),
            },
        }
    }

    /// How high it is once open at the foot of a page.
    pub fn tall(&self, team: &Team, page: Rect) -> f32 {
        let rows = thick(team.members.len() > MANY).0 * team.members.len() as f32 + 12.0;
        HOURS + rows.min((page.height() / 2.0 - HOURS).floor())
    }

    /// Opened: the hours, then a row for each of them, that opens its conversation.
    pub fn show(&mut self, ui: &mut Ui, set: &Setter, team: &Team, place: Rect, orders: &mut Vec<Order>) {
        self.read(team);
        let theme = set.theme;
        let foot = CornerRadius { sw: RADIUS_LG, se: RADIUS_LG, ..CornerRadius::ZERO };
        ui.painter().rect_filled(place, foot, theme.card);
        ui.painter().hline(place.x_range(), place.top() + 0.5, Theme::hairline(theme.edge));
        let (row, scale) = thick(team.members.len() > MANY);
        let inside = place.shrink2(vec2(EDGE, 0.0));
        let names = if team.members.len() > MANY { 262.0 } else { 206.0_f32 }.min(inside.width() * 0.3);
        let tells = if inside.width() > TOLD { TELLS } else { 8.0 };
        let slice = wave::slice(self.seconds, ((inside.width() - names - tells) / scale.pitch()) as usize);
        self.opened.lay(self.known, slice, scale, &self.lines);

        let left = inside.left() + names;
        let tracks = egui::Rangef::new(left, left + (self.seconds / slice).ceil() * scale.pitch());
        let body = Rect::from_min_max(pos2(place.left(), place.top() + HOURS), place.max);
        let pointed =
            ui.input(|input| input.pointer.hover_pos()).filter(|to| body.contains(*to) && tracks.contains(to.x));
        let pointed = pointed.map(|to| ((to.x - left) / scale.pitch()).floor());
        self.hours(ui, set, pos2(left, place.top() + 20.0), slice, pointed);
        if icon_button(
            ui,
            set,
            pos2(place.right() - 25.0, place.top() + 19.0),
            icon::CLOSE,
            16.0,
            set.words.say(CLOSE_SCORE),
            true,
        ) {
            orders.push(Order::Score);
        }
        ui.scope_builder(UiBuilder::new().max_rect(body).id_salt("score"), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let all = vec2(body.width(), row * team.members.len() as f32);
                let (_, all) = ui.allocate_space(all + vec2(0.0, 8.0));
                if let Some(column) = pointed {
                    let at = pos2(left + column * scale.pitch() - 3.0, all.top());
                    ui.painter().rect_filled(Rect::from_min_size(at, vec2(9.0, all.height())), 4.5, theme.active);
                }
                for (index, member) in team.members.iter().enumerate() {
                    let line = Rect::from_min_size(all.min + vec2(0.0, index as f32 * row), vec2(all.width(), row));
                    if ui.is_rect_visible(line) {
                        let at = pointed.map(|column| column * slice);
                        self.row(ui, set, team, index, line.shrink2(vec2(EDGE, 0.0)), names, at);
                        let name = format!("{}, {}", member.name, self.word(set, member, index, None, 400.0).text());
                        let rect = line.shrink2(vec2(EDGE - 12.0, 0.0));
                        if press(ui, ui.scope_id().with(index), rect, &name, Look::Bare, theme).clicked() {
                            orders.push(Order::Show(Shown::Thread(member.thread)));
                        }
                    }
                }
            });
        });
        wake(ui, team);
    }

    /// The name of one, its line, and its words beside it when there is room for them.
    #[expect(clippy::too_many_arguments, reason = "a row is all of these")]
    fn row(&self, ui: &Ui, set: &Setter, team: &Team, index: usize, place: Rect, names: f32, at: Option<f32>) {
        let (theme, member, line, middle) = (set.theme, &team.members[index], &self.lines[index], place.center().y);
        let absent = at.is_some_and(|at| at < line.from || at >= line.to && member.state == State::Done);
        let ink = if absent { theme.suggestion } else { theme.foreground };
        let size = if team.members.len() > MANY { TEXT_META } else { TEXT_BODY };
        put(ui, pos2(place.left(), middle), set.line(&member.name, Theme::text(Face::Text, size, ink), names - 14.0));
        self.opened.paint(ui, set, place.with_min_x(place.left() + names), index, team, false);
        let pitch = TURN.pitch() / self.opened.slice;
        if member.state == State::Done {
            let tick = set.icon(icon::CHECK, 13.0, theme.success);
            put(
                ui,
                pos2(place.left() + names + (line.to * pitch / TURN.pitch()).ceil() * TURN.pitch() + 4.0, middle),
                tick,
            );
        }
        if place.width() > TOLD {
            let left = place.left() + names + (self.seconds / self.opened.slice).ceil() * TURN.pitch() + 34.0;
            put(ui, pos2(left, middle), self.word(set, member, index, at, place.right() - left));
        }
    }

    /// Round moments over the lines, or only the one under the pointer near it.
    fn hours(&self, ui: &Ui, set: &Setter, at: Pos2, slice: f32, pointed: Option<f32>) {
        let points = |seconds: f32| seconds / slice * TURN.pitch();
        let every = [300.0, 600.0, 1200.0, 1800.0, 3600.0, 7200.0];
        let every = every.into_iter().find(|every| points(*every) >= 48.0).unwrap_or(14400.0);
        let here = pointed.map(|column| column * TURN.pitch() + 1.5);
        let mut moment = 0.0;
        while moment <= self.seconds {
            let left = points(moment);
            if here.is_none_or(|here| (left + 12.0 - here).abs() >= 56.0) {
                let name = if moment == 0.0 { "0".into() } else { set.words.minutes(moment) };
                put(ui, at + vec2(left, 0.0), meta(set, name, set.theme.suggestion));
            }
            moment += every;
        }
        if let (Some(here), Some(column)) = (here, pointed) {
            let name = meta(set, set.words.lasted(column * slice), set.theme.foreground);
            let half = name.size().x / 2.0;
            put(ui, at + vec2((here - half).max(0.0), 0.0), name);
        }
    }
}

impl Line {
    fn of(team: &Team, member: &Member, now: Time) -> Self {
        let mut line = Self { from: f32::MAX, to: 0.0, steps: Vec::new() };
        for turn in &member.turns {
            let Some(start) = turn.started_at else {
                continue;
            };
            let work = Work::of(turn.steps.clone(), Course::of(turn.status, start, turn.finished_at), now);
            let by = (start.0 - team.from.0) as f32 / 1000.0;
            line.from = line.from.min(by);
            line.to = line.to.max(by + work.seconds);
            line.steps.extend(work.steps.into_iter().map(|step| Step { start: (step.start + by).max(0.0), ..step }));
        }
        line
    }
}

impl Drawn {
    fn paint(&self, ui: &Ui, set: &Setter, place: Rect, index: usize, team: &Team, lit: bool) {
        let lit = if lit || team.members[index].state == State::Works { 1.0 } else { 0.0 };
        let bars = self.bars.get(index).map_or(&[][..], |bars| bars);
        wave::paint(ui.painter(), set.theme, place, bars, wave::Look { lit, step: None, still: true });
    }
}

/// Who has a line in the conversation: all of them, or once they are many those who are not done.
fn shown(team: &Team) -> Vec<usize> {
    let many = team.members.len() > MANY;
    let shown = |(_, member): &(usize, &Member)| !many || member.state != State::Done;
    team.members.iter().enumerate().filter(shown).map(|(index, _)| index).collect()
}

/// Draws a text from there, around that middle.
fn put(ui: &Ui, at: Pos2, galley: Arc<Galley>) {
    ui.painter().galley(pos2(at.x, at.y - galley.size().y / 2.0), galley, Color32::PLACEHOLDER);
}

/// The clock ticks as long as one of them is at work.
fn wake(ui: &Ui, team: &Team) {
    if team.count(State::Works) > 0 {
        let into = (Time::now().0 - team.from.0).rem_euclid(1000);
        ui.ctx().request_repaint_after(Duration::from_millis(1000 - into as u64));
    }
}
