//! The mochis, above the projects: the face of each, and how it stands. A press opens its conversation.

pub mod approval;
pub mod head;
pub mod sheet;

pub use sheet::{Sheet, What, runs};

use crate::{
    app::{Order, Shown, View},
    asks, cut,
    order::State,
    portraits::{Portrait, ROUND, Stand},
    sheet::{Look, Setter, press},
    state,
    store::{News, Store},
    theme::{Face, RADIUS_LG, TEXT_META, Theme, icon},
};
use api::{
    MochiId, ThreadId,
    mochis::{Get, MochiParams, NextWake, Open, Profile, Snapshot, Standing, State as Stands, Status},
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

/// The mochi whose conversation is in view, with what is known of all of them.
#[derive(Clone, Copy)]
pub struct Here<'a> {
    pub known: &'a Snapshot,
    pub profile: &'a Profile,
    pub status: Option<&'a Status>,
    pub thread: ThreadId,
}

impl<'a> View<'a> {
    pub fn mochi(&self) -> Option<Here<'a>> {
        let Shown::Thread(thread) = self.shown else {
            return None;
        };
        Here::of(self.store, thread)
    }
}

impl<'a> Here<'a> {
    pub fn of(store: &'a Store, thread: ThreadId) -> Option<Self> {
        let known = store.facts.known::<Get>()?;
        let session = known.sessions.iter().find(|session| session.thread_id == thread)?;
        let profile = known.profiles.iter().find(|profile| profile.id == session.agent_id)?;
        let status = known.status.iter().find(|status| status.agent_id == profile.id);
        Some(Self { known, profile, status, thread })
    }

    /// It wakes by itself.
    pub fn is_up(&self) -> bool {
        self.profile.own.status == Standing::Active
    }
}

/// Those that are not put away: the ones with a pin, then the oldest.
pub fn of(known: &Snapshot) -> Vec<Mochi> {
    let mut profiles: Vec<_> = known.profiles.iter().collect();
    profiles.retain(|profile| profile.own.status != Standing::Archived);
    profiles.sort_by_key(|profile| (profile.own.pinned != Some(true), profile.created_at));
    let mochi = |profile: &Profile| {
        let status = known.status.iter().find(|status| status.agent_id == profile.id);
        let state = status.map_or(State::Rests, |status| match status.state {
            Stands::Working => State::Works,
            Stands::Queued => State::Queued,
            Stands::Waiting => State::Waits,
            Stands::Error => State::Failed,
            Stands::Idle | Stands::Paused | Stands::Archived if status.unread > 0 => State::New,
            Stands::Idle | Stands::Paused | Stands::Archived => State::Rests,
        });
        Mochi {
            id: profile.id,
            thread: status.and_then(|status| status.thread_id),
            state,
            asleep: status.is_some_and(|status| status.state == Stands::Paused),
            portrait: Portrait::of(profile.id, &profile.own.name, &profile.own.avatar),
            name: profile.own.name.clone(),
            doing: status.and_then(|status| status.problem.clone().or_else(|| status.activity.clone())),
            wake: status.and_then(|status| status.next_wake.clone()),
            unread: status.map_or(0, |status| status.unread),
        }
    };
    profiles.into_iter().map(mochi).collect()
}

pub fn show(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let mochis = &view.store.mochis;
    if view.store.facts.known::<Get>().is_none() {
        return;
    }
    let across = (ui.available_width() / TILE.x) as usize;
    let tall = (mochis.len() + 1).div_ceil(across) as f32 * TILE.y;
    let area = ui.allocate_response(vec2(ui.available_width(), tall + 6.0), Sense::hover()).rect;
    let tile = |place: usize| {
        let at = vec2((place % across) as f32, (place / across) as f32) * TILE;
        Rect::from_min_size(area.min + at, TILE)
    };
    for (place, mochi) in mochis.iter().enumerate() {
        if ui.is_rect_visible(tile(place)) {
            one(ui, view, mochi, tile(place), orders);
        }
    }
    another(ui, view.set, tile(mochis.len()), orders);
}

/// Where a new one is made.
fn another(ui: &Ui, set: &Setter, tile: Rect, orders: &mut Vec<Order>) {
    let (theme, name) = (set.theme, set.words.say(sheet::NEW));
    let place = Rect::from_center_size(pos2(tile.center().x, tile.top() + 7.0 + ROUND), Vec2::splat(32.0));
    if press(ui, Id::unique("new mochi"), place, name, Look::Outline, theme).on_hover_text(name).clicked() {
        orders.push(Order::Mochi(Some(What::New)));
    }
    let mark = set.icon(icon::PLUS, 16.0, theme.muted);
    ui.painter().galley(place.center() - mark.size() / 2.0, mark, theme.muted);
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
    let asked =
        mochi.portrait.show(ui, set, middle, Stand { state: mochi.state, asleep: mochi.asleep, lit, round: ROUND });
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
        orders.push(mochi.thread.map_or(meet(mochi.id), |thread| Order::Show(Shown::Thread(thread))));
    }
}

/// Goes to its conversation, which the core finds or makes.
pub fn meet(agent_id: MochiId) -> Order {
    Order::ask::<Open>(MochiParams { agent_id }, |opened| News::Met(opened.thread_id))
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
