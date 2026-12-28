//! How a conversation stands, as a mark and a few words: the same in the list, under a row and in the title.

use crate::{
    app::View,
    menu::going,
    order::{Awaited, Row, State, asleep_until, spoken},
    sheet::{Setter, meta, spinner},
    signs,
    theme::{Face, Theme, icon},
    times::elapsed,
};
use api::{Time, threads::Thread};
use egui::{Color32, Pos2, Rect, Ui, Vec2, pos2};

pub fn color(theme: &Theme, state: State) -> Color32 {
    match state {
        State::Waits => theme.live,
        State::Failed => theme.danger,
        State::Works | State::Awaits(_) | State::Queued => theme.accent_text,
        State::New => theme.success,
        State::Stopped | State::Rests => theme.muted,
    }
}

/// How long it has been at it when that counts, a word for how it stands, or when the person last spoke in it.
pub fn said(set: &Setter, row: &Row, spoken: Time) -> String {
    match row.since {
        Some(since) => {
            set.ctx.request_repaint_after_secs(1.0);
            elapsed(set.words, since, Time::now())
        }
        None => set.words.state(row.state).map_or_else(|| set.words.ago(spoken), Into::into),
    }
}

/// Draws the mark of a state in the middle of a square of 12.
pub fn mark(ui: &Ui, set: &Setter, state: State, center: Pos2) {
    let ink = color(set.theme, state);
    let drawn = |icon| {
        let icon = set.icon(icon, 11.0, ink);
        ui.painter().galley(center - icon.size() / 2.0, icon, ink);
    };
    match state {
        State::Waits => drop(ui.painter().circle_filled(center, 4.0, ink)),
        State::Failed => {
            ui.painter().circle_filled(center, 6.0, ink);
            let sign = set.line("!", Theme::text(Face::Bold, 9.5, Color32::WHITE), f32::INFINITY);
            ui.painter().galley(center - sign.size() / 2.0, sign, Color32::WHITE);
        }
        State::Stopped => drop(ui.painter().rect_filled(Rect::from_center_size(center, Vec2::splat(9.0)), 1, ink)),
        State::Works => spinner(ui, center, 4.25, ink),
        State::Queued => drop(ui.painter().circle_stroke(center, 4.25, egui::Stroke::new(1.5, ink))),
        State::Awaits(what) => match what {
            Awaited::Crew | Awaited::Agent => drawn(icon::BOT),
            Awaited::Monitor => drawn(icon::RADAR),
            Awaited::Checks => drawn(icon::PULL_OPEN),
            Awaited::Shell => drawn(icon::TERMINAL),
            Awaited::Workflow | Awaited::Other => drop(ui.painter().circle_filled(center, 3.0, ink)),
        },
        State::New | State::Rests => {}
    }
}

/// Draws how a conversation stands to the left of a point, and says where that begins.
pub fn show(ui: &Ui, view: &View, thread: &Thread, row: &Row, right: Pos2) -> f32 {
    let View { set, store, .. } = *view;
    let ink = color(set.theme, row.state);
    let said = match asleep_until(thread, Time::now()) {
        Some(until) if row.since.is_none() => set.words.due(until),
        _ => said(set, row, spoken(thread)),
    };
    let said = meta(set, said, ink);
    let left = right.x - said.size().x;
    ui.painter().galley(pos2(left, right.y - said.size().y / 2.0), said, ink);
    // Its steps are only asked for when a wave shows them.
    if row.state == State::Works
        && let Some(steps) = store.steps.get(&thread.id)
    {
        signs::show(ui, set.theme, thread, steps, pos2(left - 7.0, right.y));
        return left - 7.0 - signs::WIDTH;
    }
    if matches!(row.state, State::New | State::Rests) {
        return left;
    }
    let aside = if row.state == State::Waits { 7.5 } else { 10.0 };
    mark(ui, set, row.state, pos2(left - aside, right.y));
    left - 16.0
}

/// What a card says of a conversation at length, and a reader of the screen.
pub fn tell(set: &Setter, thread: &Thread, row: &Row) -> String {
    let mut told = match (set.words.state(row.state), row.since) {
        (Some(state), Some(since)) => {
            format!("{state}, {}", elapsed(set.words, since, Time::now()))
        }
        (Some(state), None) => state.into(),
        (None, _) => set.words.moment(spoken(thread)),
    };
    let back = asleep_until(thread, Time::now()).map(|until| set.words.back(until));
    for line in back.into_iter().chain(going(set.words, thread)) {
        told.push('\n');
        told.push_str(&line);
    }
    for (count, asks) in [(row.crew - row.asking, false), (row.asking, true)] {
        if count > 0 {
            told.push('\n');
            told.push_str(&set.words.crew(count, asks));
        }
    }
    told
}
