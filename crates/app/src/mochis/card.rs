//! The card of a mochi in the list: its face in its ring, its name, and under it what it does, what it asks or why it
//! failed, whole on two lines. At rest it says what wakes it, and when.

use super::{Mochi, builtin, face, said, sheet::MORNING, step};
use crate::{
    app::{Order, Shown, View},
    menu,
    order::{Row, State},
    portraits::Stand,
    sheet::{Look, Setter, meta, press, spinner},
    sidebar::rollup::Rollup,
    state,
    store::Request,
    texts::PAUSED,
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_META, Theme},
    times::{elapsed, local},
    words::Words,
};
use api::Time;
use chrono::{Datelike, Local};
use egui::{Color32, Galley, Id, Pos2, Rect, Response, Ui, Vec2, pos2, text::LayoutJob, vec2};
use std::sync::Arc;

/// How far its face reaches from its middle, and where what is beside it begins.
const FACE: f32 = 13.0;
const TEXT: f32 = 41.0;
/// Of its name, and of a line under it.
const NAME: f32 = 18.55;
const LINE: f32 = 18.225;
/// The least room its name and its line keep beside the time it wakes at.
const LEAST: f32 = 60.0;

/// What is laid out of one before it is drawn.
pub struct Head {
    pub id: Id,
    pub tall: f32,
    on: bool,
    name: Arc<Galley>,
    /// What it says under its name, and since when it does that.
    line: Arc<Galley>,
    lines: f32,
    since: Option<Arc<Galley>>,
    /// When it wakes, shortly at the end and whole under the rest.
    wake: Option<Arc<Galley>>,
    date: Option<Arc<Galley>>,
    unread: Option<Arc<Galley>>,
    rollup: Option<Rollup>,
}

/// Whether its conversation is the one on screen.
pub fn is_on(view: &View, mochi: &Mochi) -> bool {
    mochi.thread.is_some_and(|thread| view.shown == Shown::Thread(thread))
}

/// How many of its answers nobody read. The one on screen is read.
pub fn unread(view: &View, mochi: &Mochi) -> u32 {
    if is_on(view, mochi) { 0 } else { mochi.unread }
}

/// What it does, asks or waits for, and the ink of that.
pub fn line(view: &View, mochi: &Mochi) -> (String, Color32) {
    let (words, theme) = (view.set.words, view.set.theme);
    let doing = || mochi.doing.as_ref().map(|doing| words.kept(doing));
    match mochi.state {
        State::Works | State::Awaits(_) => {
            let progress = mochi.thread.and_then(|thread| view.store.thread(thread)?.progress.as_ref());
            let step = step::said(words, progress, mochi.doing.as_deref());
            (step.unwrap_or_else(|| words.say(Text("Working", "Au travail")).into()), theme.muted)
        }
        State::Waits => {
            let asked = mochi.thread.and_then(|thread| view.store.request(thread));
            let asked = asked.map(|asked| match asked {
                Request::Question(asked) => asked.text.lines().next().unwrap_or_default().trim().into(),
                Request::Permission(_) | Request::Window(..) => crate::asks::about(words, asked),
            });
            (asked.unwrap_or_else(|| words.say(Text("Waiting for you", "Vous attend")).into()), theme.live)
        }
        State::Failed | State::Stopped => {
            let failed = Text("Its last turn failed", "Son dernier tour a échoué");
            (doing().unwrap_or_else(|| words.say(failed).into()), theme.danger)
        }
        State::Queued => (words.say(Text("Queued", "En file")).into(), theme.muted),
        State::New | State::Rests if mochi.asleep => (words.say(PAUSED).into(), theme.subtle),
        State::New | State::Rests => {
            let wake = mochi.wake.as_ref().map(|wake| match &*wake.label {
                label if label == MORNING.0 => words.say(MORNING).into(),
                label => label.trim_end_matches(['.', ' ']).to_string(),
            });
            (wake.unwrap_or_else(|| words.say(Text("Idle", "Au repos")).into()), theme.subtle)
        }
    }
}

/// When it wakes, in the few letters that the end of a card has room for.
fn soon(words: &Words, at: Time) -> String {
    let (then, now) = (local(at), Local::now());
    match (then.date_naive() - now.date_naive()).num_days() {
        0..7 => {
            let said = words.moment(at);
            let (day, time) = said.rsplit_once(' ').unwrap_or(("", &said));
            // An hour has no zero before it here.
            format!("{day} {}", time.strip_prefix('0').unwrap_or(time)).trim_start().into()
        }
        _ if then.year() == now.year() => words.short_day(at, false),
        _ => format!("{} {}", words.short_day(at, false), then.year()),
    }
}

/// Lays one out, in a card this wide. `rows` are the conversations it hides.
pub fn lay(view: &View, mochi: &Mochi, wide: f32, rows: &[Row]) -> Head {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let id = Id::unique(("mochi", view.seat, mochi.id));
    let mut room = wide - TEXT - 6.0;
    let unread = match unread(view, mochi) {
        0 => None,
        count => {
            let count = if count > 99 { "99+".into() } else { count.to_string() };
            Some(set.line(count, Theme::text(Face::Title, TEXT_META, theme.background), 60.0))
        }
    };
    room -= unread.as_ref().map_or(0.0, |count| pill(count) + 9.0);
    let wake = mochi.wake.as_ref().map(|wake| meta(set, soon(words, wake.at), theme.muted));
    let wake = wake.filter(|wake| room - wake.size().x - 9.0 > LEAST);
    room -= wake.as_ref().map_or(0.0, |wake| wake.size().x + 9.0);
    let since = mochi.thread.filter(|_| mochi.state == State::Works);
    let since = since.and_then(|thread| view.store.thread(thread)?.running_since).map(|since| {
        set.ctx.request_repaint_after_secs(1.0);
        meta(set, format!("· {}", elapsed(words, since, Time::now())), theme.subtle)
    });
    let (said, ink) = line(view, mochi);
    let most = if matches!(mochi.state, State::Waits | State::Failed | State::Stopped) { 2 } else { 1 };
    let line = clamp(set, said, ink, (room - since.as_ref().map_or(0.0, |since| since.size().x + 4.0), most));
    let date = mochi.wake.as_ref().filter(|_| set.ctx.memory(|memory| memory.has_focus(id)));
    let date = date.map(|wake| clamp(set, words.due(wake.at), theme.muted, (room, 2)));
    let rollup = Rollup::of(rows.iter());
    let beside = rollup.map_or(0.0, |rollup| rollup.wide(set) + 5.0)
        + if mochi.builtin { builtin::width(set) + 5.0 } else { 0.0 };
    let name = Theme::text(Face::Title, TEXT_META, theme.foreground);
    let name = set.line(&mochi.name, name, (room - beside).max(24.0));
    let lines = line.rows.len() as f32 * LINE;
    let under = date.as_ref().map_or(0.0, |date| date.rows.len() as f32 * LINE);
    let tall = (10.0 + NAME + lines + under).max(42.0);
    Head { id, tall, on: is_on(view, mochi), name, line, lines, since, wake, date, unread, rollup }
}

/// A text on this many lines at most.
fn clamp(set: &Setter, text: String, ink: Color32, (wide, rows): (f32, usize)) -> Arc<Galley> {
    let mut format = Theme::text(Face::Text, TEXT_META, ink);
    format.line_height = Some(LINE);
    let mut job = LayoutJob::single_section(text.replace('\n', " "), format);
    (job.wrap.max_width, job.wrap.max_rows) = (wide.max(24.0), rows);
    set.job(job)
}

fn pill(count: &Galley) -> f32 {
    (count.size().x + 10.0).max(18.0)
}

impl Head {
    /// Draws it, and opens its conversation once it is pressed.
    pub fn show(&self, ui: &Ui, view: &View, mochi: &Mochi, place: Rect, orders: &mut Vec<Order>) -> Response {
        let (set, theme) = (view.set, view.set.theme);
        if self.on {
            ui.painter().rect_filled(place, RADIUS_MD, theme.active);
        }
        let says = said(view, mochi);
        let mut name = says.join(", ");
        if let Some(rollup) = self.rollup {
            name = format!("{name}, {}", rollup.said(set.words));
        }
        let pressed = press(ui, self.id, place, &name, Look::Bare, theme).on_hover_text(says.join("\n"));
        if menu::is_beside(ui, self.id) && !pressed.hovered() {
            ui.painter().rect_filled(place, RADIUS_MD, theme.hover);
        }
        self.face(ui, view, mochi, (place.min + vec2(6.0 + FACE, 6.0 + FACE), &pressed), orders);
        let text = pos2(place.left() + TEXT, place.top() + 5.0);
        self.words(ui, set, mochi, text);
        let (mut right, middle) = (place.right() - 6.0, place.center().y);
        if let Some(count) = &self.unread {
            let place = Rect::from_min_max(pos2(right - pill(count), middle - 8.0), pos2(right, middle + 8.0));
            ui.painter().rect_filled(place, 8, theme.foreground);
            ui.painter().galley(place.center() - count.size() / 2.0, count.clone(), theme.background);
            right = place.left() - 9.0;
        }
        if let Some(wake) = &self.wake {
            let at = pos2(right - wake.size().x, middle - wake.size().y / 2.0);
            ui.painter().galley(at, wake.clone(), theme.muted);
        }
        if pressed.clicked() {
            orders.push(face::open(mochi));
        }
        face::menu(ui, view, mochi, &pressed, orders);
        pressed
    }

    /// Its portrait, and on the corner of that the mark of what cannot wait.
    fn face(&self, ui: &Ui, view: &View, mochi: &Mochi, (at, pressed): (Pos2, &Response), orders: &mut Vec<Order>) {
        let (set, theme) = (view.set, view.set.theme);
        let lit = self.on || mochi.state != State::Rests || pressed.hovered() || pressed.has_focus();
        let stand = Stand { state: mochi.state, asleep: mochi.asleep, lit, round: FACE };
        orders.extend(mochi.portrait.show(ui, set, at, stand).map(Order::Portrait));
        let corner = at + Vec2::splat(FACE - 3.0);
        if matches!(mochi.state, State::Works | State::Waits | State::Failed) {
            ui.painter().circle_filled(corner, 6.0, theme.card);
        }
        match mochi.state {
            State::Works => spinner(ui, corner, 3.25, theme.accent),
            State::Waits => state::mark(ui, set, State::Waits, corner),
            State::Failed => {
                ui.painter().circle_filled(corner, 5.0, theme.danger);
                let sign = set.line("!", Theme::text(Face::Bold, 7.5, Color32::WHITE), f32::INFINITY);
                ui.painter().galley(corner - sign.size() / 2.0, sign, Color32::WHITE);
            }
            State::Stopped | State::Awaits(_) | State::Queued | State::New | State::Rests => {}
        }
    }

    /// Its name with what stands beside it, then its lines.
    fn words(&self, ui: &Ui, set: &Setter, mochi: &Mochi, at: Pos2) {
        let (theme, middle) = (set.theme, at.y + NAME / 2.0);
        ui.painter().galley(pos2(at.x, middle - self.name.size().y / 2.0), self.name.clone(), theme.foreground);
        let mut left = at.x + self.name.size().x + 5.0;
        if mochi.builtin {
            left = builtin::sign(ui, set, pos2(left, middle)).right() + 5.0;
        }
        if let Some(rollup) = self.rollup {
            rollup.show(ui, set, self.id.with("rollup"), pos2(left, middle));
        }
        let top = at.y + NAME;
        ui.painter().galley(pos2(at.x, top), self.line.clone(), theme.muted);
        if let Some(since) = &self.since {
            let at = pos2(at.x + self.line.size().x + 4.0, top + (LINE - since.size().y) / 2.0);
            ui.painter().galley(at, since.clone(), theme.subtle);
        }
        if let Some(date) = &self.date {
            ui.painter().galley(pos2(at.x, top + self.lines), date.clone(), theme.muted);
        }
    }
}
