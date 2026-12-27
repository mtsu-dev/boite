//! The end of a row: how the conversation stands, then its subagents, which stay there under the pointer.

use crate::{
    app::{Reached, View},
    order::{Awaited, Row, State, asleep_until, spoken},
    sheet::{Look, Setter, meta, press},
    sidebar::machines::OFFLINE,
    state,
    theme::{Face, RADIUS_SM, Theme, icon},
};
use api::{Time, threads::Thread};
use egui::{Id, Pos2, Rect, Ui, pos2, vec2};

/// How many subagents are at work or wait, up to that point. A press shows each of them under the row. Says whether it
/// was pressed, and where what comes before it ends.
pub fn crew(ui: &Ui, view: &View, thread: &Thread, (row, open): (&Row, bool), right: Pos2) -> (bool, Pos2) {
    let (set, theme) = (view.set, view.set.theme);
    let shown = if row.crew > 0 { row.crew } else { row.asking };
    if shown == 0 || is_stale(view, row) {
        return (false, right);
    }
    let ink = if row.asking > 0 { theme.live } else { theme.accent_text };
    let count = set.line(shown.to_string(), Theme::text(Face::Title, 12.0, ink), f32::INFINITY);
    let place = Rect::from_min_max(right - vec2(count.size().x + 23.0, 8.0), right + vec2(0.0, 8.0));
    let said = set.words.crew(shown, row.crew == 0);
    // What it takes is taller than what is seen of it.
    let pressed = press(ui, Id::unique(("crew", thread.id)), place.expand2(vec2(2.0, 6.0)), &said, Look::Drawn, theme);
    let pressed = pressed.on_hover_text(&said);
    let strength = if open || pressed.hovered() { 0.26 } else { 0.14 };
    ui.painter().rect_filled(place, RADIUS_SM, ink.gamma_multiply(strength));
    let mark = set.icon(icon::BOT, 10.0, ink);
    ui.painter().galley(pos2(place.left() + 5.0, right.y - mark.size().y / 2.0), mark, ink);
    ui.painter().galley(pos2(place.left() + 18.0, right.y - count.size().y / 2.0), count, ink);
    (pressed.clicked(), place.left_center() - vec2(6.0, 0.0))
}

/// Draws how it stands to the left of a point, and says where that begins.
pub fn stands(ui: &Ui, view: &View, thread: &Thread, row: &Row, right: Pos2) -> f32 {
    let (set, theme) = (view.set, view.set.theme);
    let say = |said: String, ink| {
        let said = meta(set, said, ink);
        let left = right.x - said.size().x;
        ui.painter().galley(pos2(left, right.y - said.size().y / 2.0), said, ink);
        left
    };
    if is_stale(view, row) {
        let (left, sign) =
            (say(set.words.say(OFFLINE).into(), theme.muted), set.icon(icon::CLOUD_OFF, 11.0, theme.muted));
        ui.painter().galley(pos2(left - 15.0, right.y - sign.size().y / 2.0), sign, theme.muted);
        return left - 15.0;
    }
    match (row.state, row.since) {
        // The chip that follows is the sign of its subagents.
        (State::Awaits(Awaited::Crew), Some(_)) if row.crew > 0 => {
            say(state::said(set, row, spoken(thread)), state::color(theme, row.state))
        }
        // The second line has when it comes back.
        (State::New | State::Rests, None) if asleep_until(thread, Time::now()).is_some() => {
            say(set.words.ago(spoken(thread)), theme.subtle)
        }
        _ => state::show(ui, view, thread, row, right),
    }
}

/// Whether it was at work when its machine went away: what it does now is not known.
fn is_stale(view: &View, row: &Row) -> bool {
    row.state.is_busy() && is_out(view)
}

pub fn is_out(view: &View) -> bool {
    view.machines.reached(view.seat) != Reached::Ready
}

/// A small sign before the state, and what it says. Gives where it begins.
pub fn sign(ui: &Ui, set: &Setter, id: Id, (sign, ink): (char, egui::Color32), (center, said): (Pos2, &str)) -> f32 {
    let sign = set.icon(sign, 12.0, ink);
    ui.painter().galley(center - sign.size() / 2.0, sign, ink);
    if !said.is_empty() {
        crate::card::signs::label(ui, id, Rect::from_center_size(center, vec2(12.0, 18.0)), said);
    }
    center.x - 6.0
}
