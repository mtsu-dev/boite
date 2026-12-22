//! The mochis, above the projects: the face of each, and how it stands. A press opens its conversation.

use crate::{
    app::{Order, Shown, View},
    asks, cut,
    order::State,
    portraits::{Portrait, ROUND, Stand},
    sheet::{Look, press},
    state,
    theme::{Face, RADIUS_LG, TEXT_META, Theme},
};
use api::{
    MochiId, ThreadId,
    mochis::{self, NextWake, Snapshot, Standing},
};
use egui::{Id, Rect, Sense, Ui, Vec2, pos2, vec2};

const TILE: Vec2 = vec2(62.0, 76.0);

pub struct Mochi {
    id: MochiId,
    pub name: String,
    pub thread: Option<ThreadId>,
    state: State,
    /// Nothing wakes it.
    asleep: bool,
    /// What it does, or why it cannot.
    doing: Option<String>,
    wake: Option<NextWake>,
    unread: u32,
    pub portrait: Portrait,
}

/// Those that are not put away: the ones with a pin, then the oldest.
pub fn of(known: Snapshot) -> Vec<Mochi> {
    let mut profiles = known.profiles;
    profiles.retain(|profile| profile.own.status != Standing::Archived);
    profiles.sort_by_key(|profile| (profile.own.pinned != Some(true), profile.created_at));
    let mochi = |profile: mochis::Profile| {
        let status = known.status.iter().find(|status| status.agent_id == profile.id);
        let state = status.map_or(State::Rests, |status| match status.state {
            mochis::State::Working => State::Works,
            mochis::State::Queued => State::Queued,
            mochis::State::Waiting => State::Waits,
            mochis::State::Error => State::Failed,
            mochis::State::Idle | mochis::State::Paused | mochis::State::Archived if status.unread > 0 => State::New,
            mochis::State::Idle | mochis::State::Paused | mochis::State::Archived => State::Rests,
        });
        Mochi {
            id: profile.id,
            thread: status.and_then(|status| status.thread_id),
            state,
            asleep: status.is_some_and(|status| status.state == mochis::State::Paused),
            portrait: Portrait::of(profile.id, &profile.own.name, &profile.own.avatar),
            name: profile.own.name,
            doing: status.and_then(|status| status.problem.clone().or_else(|| status.activity.clone())),
            wake: status.and_then(|status| status.next_wake.clone()),
            unread: status.map_or(0, |status| status.unread),
        }
    };
    profiles.into_iter().map(mochi).collect()
}

pub fn show(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let mochis = &view.store.mochis;
    if mochis.is_empty() {
        return;
    }
    let across = (ui.available_width() / TILE.x) as usize;
    let tall = mochis.len().div_ceil(across) as f32 * TILE.y;
    let area = ui.allocate_response(vec2(ui.available_width(), tall + 6.0), Sense::hover()).rect;
    for (place, mochi) in mochis.iter().enumerate() {
        let at = vec2((place % across) as f32, (place / across) as f32) * TILE;
        let tile = Rect::from_min_size(area.min + at, TILE);
        if ui.is_rect_visible(tile) {
            one(ui, view, mochi, tile, orders);
        }
    }
}

fn one(ui: &Ui, view: &View, mochi: &Mochi, tile: Rect, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let on = mochi.thread.is_some_and(|thread| view.shown == Shown::Thread(thread));
    if on {
        ui.painter().rect_filled(tile, RADIUS_LG, theme.active);
    }
    let said = said(view, mochi);
    let pressed = press(ui, Id::unique(("mochi", mochi.id)), tile, &said.join(", "), Look::Bare, theme);
    let pressed = pressed.on_hover_text(said.join("\n"));
    let middle = pos2(tile.center().x, tile.top() + 7.0 + ROUND);
    let lit = on || mochi.state != State::Rests || pressed.hovered() || pressed.has_focus();
    let asked = mochi.portrait.show(ui, set, middle, Stand { state: mochi.state, asleep: mochi.asleep, lit });
    orders.extend(asked.map(Order::Portrait));
    let corner = middle + Vec2::splat(ROUND * 0.72);
    if mochi.state == State::New {
        ui.painter().circle_filled(corner, 4.0, theme.foreground);
    } else if mochi.state != State::Rests {
        ui.painter().circle_filled(corner, 8.0, if on { theme.active } else { theme.frame });
        state::mark(ui, set, mochi.state, corner);
    }
    let name = set.line(&mochi.name, Theme::text(Face::Text, TEXT_META, theme.foreground), f32::INFINITY);
    let wide = name.size().x.min(tile.width() - 8.0);
    let line = Rect::from_center_size(pos2(middle.x, tile.bottom() - 14.0), vec2(wide, name.size().y));
    cut::line(ui, name, line, if on { theme.active } else { theme.frame });
    if pressed.clicked() {
        orders.push(mochi.thread.map_or(Order::Meet(mochi.id), |thread| Order::Show(Shown::Thread(thread))));
    }
}

/// Its name, how it stands, what it does or asks, when it wakes, and what it said that nobody read.
fn said(view: &View, mochi: &Mochi) -> Vec<String> {
    let words = view.set.words;
    let asked = mochi.thread.and_then(|thread| view.store.request(thread)).map(|asked| asks::about(words, asked));
    let wake = mochi.wake.as_ref().map(|wake| words.next_wake(wake.at, &wake.label));
    let unread = (mochi.unread > 0).then(|| words.new_replies(mochi.unread));
    let parts = [words.state(mochi.state).map(Into::into), asked.or_else(|| mochi.doing.clone()), wake, unread];
    [Some(mochi.name.clone())].into_iter().chain(parts).flatten().collect()
}
