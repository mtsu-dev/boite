//! A mochi that nobody gave anything yet: the way to its first task, over its empty conversation and on its desk.

use super::Here;
use crate::{
    app::{Order, View},
    order::{Row, State},
    portraits::Stand,
    sheet::{Look, press},
    texts::Text,
    theme::{Face, TEXT_BODY, Theme},
};
use api::mochis::Standing;
use egui::{Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

pub const NOTHING: Text = Text("Nothing on its desk yet.", "Rien sur son bureau pour l'instant.");
pub const GIVE: Text = Text("Give it a task", "Lui confier une tâche");

/// How far its face reaches from its middle, and the room between two things.
const FACE: f32 = 20.0;
const GAP: f32 = 12.0;

/// Says it in the conversation, until something is said there or put on its desk.
pub fn show(ui: &Ui, view: &View, page: Rect, orders: &mut Vec<Order>) {
    // This comes first, for it costs nothing in a long conversation.
    if view.store.open.as_ref().is_none_or(|open| !open.messages.is_empty()) {
        return;
    }
    let Some(here) = view.mochi().filter(|here| waits(view, here)) else { return };
    let (set, theme) = (view.set, view.set.theme);
    let (across, mut top) = (page.center().x, page.top() + page.height() * 0.4 - 56.0);
    let portrait = view.store.mochis.iter().find(|mochi| mochi.id == here.profile.id).map(|mochi| &mochi.portrait);
    let stand = Stand { state: State::Rests, asleep: !here.is_up(), lit: true, round: FACE };
    orders.extend(portrait.and_then(|own| own.show(ui, set, pos2(across, top + FACE), stand)).map(Order::Portrait));
    top += 2.0 * FACE + GAP;
    let said = set.words.say(NOTHING);
    let line = set.line(said, Theme::text(Face::Text, TEXT_BODY, theme.muted), page.width() - 48.0);
    let place = Rect::from_min_size(pos2(across - line.size().x / 2.0, top), line.size());
    let read = ui.interact(place, Id::unique("first task"), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    ui.painter().galley(place.min, line, theme.muted);
    if view.store.guest {
        return;
    }
    let name = set.line(set.words.say(GIVE), Theme::text(Face::Text, TEXT_BODY, theme.foreground), f32::INFINITY);
    let size = vec2(name.size().x + 20.0, 28.0);
    let place = Rect::from_min_size(pos2(across - size.x / 2.0, place.bottom() + GAP), size);
    if press(ui, Id::unique("give a task"), place, set.words.say(GIVE), Look::Outline, theme).clicked() {
        orders.push(Order::Task);
    }
    ui.painter().galley(place.center() - name.size() / 2.0, name, theme.foreground);
}

fn waits(view: &View, here: &Here) -> bool {
    let busy = view.store.thread(here.thread).is_none_or(|thread| Row::one(view.store, thread).state.is_busy());
    let known = &here.known.watches;
    !busy
        && here.profile.own.status != Standing::Archived
        && !known.iter().any(|watch| watch.agent_id == here.profile.id)
}
