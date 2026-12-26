//! A conversation in the list: its provider, its name and how it stands, then on a second line, when there is something
//! to say, its pull request, its subagents and its branch.

mod quick;

use crate::{
    app::{Order, Shown, View},
    cut, logo, menu,
    naming::{Named, Naming},
    order::{Row, State},
    sheet::{Look, Setter, press},
    state,
    store::Store,
    texts::{DONE, MARK_DONE, Text},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
    undo,
};
use api::{ThreadId, pulls::PullState, threads::Thread};
use egui::{Color32, FontId, Id, PointerButton, Pos2, Rect, RectAlign, Response, Stroke, Tooltip, Ui, pos2, vec2};

const ACTIONS: Text = Text("Conversation actions", "Actions de la conversation");
const LOW: f32 = 38.0;
const TALL: f32 = 66.0;
/// Where what a row says begins, after the mark of its provider.
const INSET: f32 = 31.0;

/// How high the row of a conversation is.
pub fn height(row: &Row, store: &Store) -> f32 {
    if row.is_tall(store) { TALL } else { LOW }
}

/// What has the keyboard when it is on this row.
pub fn id(thread: ThreadId) -> Id {
    Id::unique(("row", thread))
}

/// Says whether its subagents are to be shown under it, or not any more.
pub fn show(
    ui: &mut Ui,
    view: &View,
    (row, open): (&Row, bool),
    rect: Rect,
    naming: &mut Option<Naming>,
    orders: &mut Vec<Order>,
) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let Some(thread) = view.store.thread(row.thread) else {
        return false;
    };
    let tall = row.is_tall(view.store);
    let middle = rect.top() + if tall { 22.0 } else { 19.0 };
    let left = rect.left() + INSET;
    if let Some(name) = naming.as_mut().filter(|name| name.what == Named::Row(thread.id)) {
        let place = Rect::from_min_max(pos2(left, middle - 11.0), pos2(rect.right() - 8.0, middle + 11.0));
        if name.field(ui, set, place, FontId::proportional(TEXT_BODY), orders) {
            *naming = None;
        }
        return false;
    }
    let on = view.shown == Shown::Thread(thread.id);
    let ground = if on { theme.card.blend(theme.active) } else { theme.card };
    ui.painter().rect_filled(rect, RADIUS_MD, ground);
    let id = id(thread.id);
    let pressed = press(ui, id, rect, &thread.title, Look::Bare, theme);
    let busy = is_pointed(ui, id, rect);
    let ground = if pressed.hovered() { ground.blend(theme.hover) } else { ground };
    ask(view.store, thread, orders);

    logo::show(
        ui,
        set,
        &thread.provider_id,
        view.store.agent(&thread.provider_id),
        pos2(rect.left() + 14.0, middle),
        14.0,
    );
    let right = rect.right() - 11.0;
    let end = if busy {
        let at = pos2(right - 8.0, middle);
        if quick::are_asked(ui, thread) {
            quick::show(ui, view, thread, at, orders)
        } else {
            actions(ui, view, thread, row, at, orders)
        }
    } else {
        let left = state::show(ui, view, thread, row, pos2(right, middle));
        let left = if thread.pinned { mark(ui, set, icon::PIN, pos2(left - 11.0, middle)) } else { left };
        let unsent = !on && view.store.unsent.contains(&thread.id);
        if unsent { mark(ui, set, icon::PENCIL, pos2(left - 11.0, middle)) } else { left }
    };
    let face = if tall { Face::Title } else { Face::Text };
    let title = set.line(&thread.title, Theme::text(face, TEXT_BODY, theme.foreground), f32::INFINITY);
    let place = Rect::from_min_max(pos2(left, middle - 14.0), pos2(end - 8.0, middle + 14.0));
    let whole = cut::line(ui, title, place, ground);

    let under = Rect::from_min_max(pos2(left, middle + 14.0), pos2(right, rect.bottom()));
    let asked = tall && second(ui, view, thread, (row, open), (under, ground), orders);
    describe(ui, view, thread, row, &pressed, whole);
    menu::beside(ui, &pressed, |ui| menu::conversation(ui, view, thread, Named::Row(thread.id), orders));
    if pressed.clicked() {
        orders.push(Order::Show(Shown::Thread(thread.id)));
    }
    // From the keyboard one goes on in the list; the pointer has the hands free to write.
    if pressed.clicked_by(PointerButton::Primary) {
        orders.push(Order::Run("focus-composer".into()));
    }
    asked
}

/// Whether the pointer or the keyboard is on the row or on one of its buttons.
fn is_pointed(ui: &Ui, id: Id, rect: Rect) -> bool {
    let own = [id, id.with("more"), id.with("done")];
    ui.rect_contains_pointer(rect) && !ui.input(|input| input.pointer.is_decidedly_dragging())
        || ui.memory(|memory| memory.focused()).is_some_and(|focused| own.contains(&focused))
        || egui::Popup::is_id_open(ui.ctx(), id.with("more").with("popup"))
        || quick::is_used(ui, id)
}

/// The two buttons that take the place of the state: done, when nothing goes on, and all that can be done.
fn actions(ui: &Ui, view: &View, thread: &Thread, row: &Row, at: Pos2, orders: &mut Vec<Order>) -> f32 {
    let (set, words, id) = (view.set, view.set.words, id(thread.id));
    let more = menu::small(ui, set, id.with("more"), at, icon::MORE, words.say(ACTIONS));
    menu::under(&more, |ui| menu::conversation(ui, view, thread, Named::Row(thread.id), orders));
    if thread.archived || row.state.is_busy() || row.state == State::Waits {
        return at.x - 16.0;
    }
    let at = at - vec2(32.0, 0.0);
    if menu::small(ui, set, id.with("done"), at, icon::CHECK, words.say(MARK_DONE)).clicked() {
        orders.push(undo::put_away(view, thread, true));
    }
    at.x - 16.0
}

/// A small mark before the state. Says where it begins.
fn mark(ui: &Ui, set: &Setter, mark: char, center: Pos2) -> f32 {
    let mark = set.icon(mark, 12.0, set.theme.muted);
    ui.painter().galley(center - mark.size() / 2.0, mark, set.theme.muted);
    center.x - 6.0
}

/// The pull request, the subagents and the branch. Says whether the subagents were pressed.
fn second(
    ui: &Ui,
    view: &View,
    thread: &Thread,
    (row, open): (&Row, bool),
    (place, ground): (Rect, Color32),
    orders: &mut Vec<Order>,
) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let middle = place.top() + 11.0;
    let mut left = place.left() + 2.0;
    if let Some(badge) = view.store.pull(thread.id) {
        let failing = is_failing(thread, badge.number);
        let (mark, ink) = match badge.state {
            PullState::Open if failing => (icon::PULL_FAILING, theme.pull_open),
            PullState::Open => (icon::PULL_OPEN, theme.pull_open),
            PullState::Merged => (icon::PULL_MERGED, theme.accent_text),
            PullState::Closed => (icon::PULL_CLOSED, theme.pull_closed),
        };
        let mark = set.icon(mark, 12.0, ink);
        ui.painter().galley(pos2(left, middle - mark.size().y / 2.0), mark, ink);
        let mut format = Theme::text(Face::Text, TEXT_META, ink);
        format.underline = Stroke::new(1.0, ink.gamma_multiply(0.45));
        let number = set.line(format!("#{}", badge.number), format, f32::INFINITY);
        let link = Rect::from_min_size(pos2(left, middle - 10.0), vec2(16.0 + number.size().x, 20.0));
        ui.painter().galley(pos2(left + 16.0, middle - number.size().y / 2.0), number, ink);
        let said = set.words.pull(badge.number, badge.state, failing);
        let id = Id::unique(("pull", thread.id));
        if press(ui, id, link.expand(2.0), &said, Look::Link, theme).on_hover_text(&said).clicked() {
            orders.push(Order::Visit(badge.url.clone()));
        }
        left = link.right() + 12.0;
    }
    let mut asked = false;
    if row.crew > 0 || row.asking > 0 {
        let chip = crew(ui, set, thread, (row, open), pos2(left, middle));
        asked = chip.clicked();
        left = chip.rect.right() + 12.0;
    }
    if let Some(branch) = &thread.branch {
        let name = set.line(branch, Theme::text(Face::Text, TEXT_META, theme.subtle), f32::INFINITY);
        let from = (place.right() - name.size().x).max(left + 16.0);
        if from < place.right() - 30.0 {
            let mark = set.icon(icon::BRANCH, 12.0, theme.subtle);
            ui.painter().galley(pos2(from - 16.0, middle - mark.size().y / 2.0), mark, theme.subtle);
            let room = Rect::from_min_max(pos2(from, middle - 10.0), pos2(place.right(), middle + 10.0));
            cut::line(ui, name, room, ground);
        }
    }
    asked
}

/// How many subagents are at work or wait. A press shows each of them under the row.
fn crew(ui: &Ui, set: &Setter, thread: &Thread, (row, open): (&Row, bool), left: Pos2) -> Response {
    let theme = set.theme;
    let ink = if row.asking > 0 { theme.live } else { theme.accent_text };
    let shown = row.crew + row.asking;
    let count = set.line(shown.to_string(), Theme::text(Face::Title, 12.5, ink), f32::INFINITY);
    let place = Rect::from_min_size(pos2(left.x, left.y - 9.0), vec2(count.size().x + 28.0, 18.0));
    let said = set.words.crew(shown, row.crew == 0);
    let pressed = press(ui, Id::unique(("crew", thread.id)), place, &said, Look::Drawn, theme).on_hover_text(&said);
    let strength = if open || pressed.hovered() { 0.26 } else { 0.14 };
    ui.painter().rect_filled(place, RADIUS_SM, ink.gamma_multiply(strength));
    let mark = set.icon(icon::BOT, 12.0, ink);
    ui.painter().galley(pos2(place.left() + 6.0, left.y - mark.size().y / 2.0), mark, ink);
    ui.painter().galley(pos2(place.left() + 22.0, left.y - count.size().y / 2.0), count, ink);
    pressed
}

/// One of the subagents, under the row of the conversation it works for.
pub fn member(ui: &Ui, view: &View, row: &Row, rect: Rect, orders: &mut Vec<Order>) {
    let (set, theme, middle) = (view.set, view.set.theme, rect.center().y);
    let Some(thread) = view.store.thread(row.thread) else {
        return;
    };
    let rect = rect.with_min_x(rect.left() + INSET - 8.0);
    let on = view.shown == Shown::Thread(thread.id);
    let ground = if on { theme.card.blend(theme.active) } else { theme.card };
    ui.painter().rect_filled(rect, RADIUS_SM, ground);
    let pressed = press(ui, Id::unique(("row", thread.id)), rect, &thread.title, Look::Bare, theme);
    if matches!(row.state, State::New | State::Rests) {
        let done = set.icon(icon::CHECK, 12.0, theme.muted);
        ui.painter().galley(pos2(rect.left() + 14.0, middle) - done.size() / 2.0, done, theme.muted);
    } else {
        state::mark(ui, set, row.state, pos2(rect.left() + 14.0, middle));
    }
    let rests = row.state == State::Rests;
    let said = if rests { set.words.say(DONE).into() } else { state::said(set, row, thread.created_at) };
    let ink = if rests || row.state == State::New { theme.suggestion } else { state::color(theme, row.state) };
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY);
    let right = rect.right() - 11.0 - said.size().x;
    ui.painter().galley(pos2(right, middle - said.size().y / 2.0), said, ink);
    let title = set.line(&thread.title, Theme::text(Face::Text, 13.0, theme.subtle), f32::INFINITY);
    let ground = if pressed.hovered() { ground.blend(theme.hover) } else { ground };
    let place = Rect::from_min_max(pos2(rect.left() + 26.0, rect.top()), pos2(right - 8.0, rect.bottom()));
    let whole = cut::line(ui, title, place, ground);
    describe(ui, view, thread, row, &pressed, whole);
    if pressed.clicked() {
        orders.push(Order::Show(Shown::Thread(thread.id)));
    }
}

/// What a row says at length: beside it once the pointer rests on it, and to a reader of the screen.
const UNSENT: Text = Text("Unsent draft", "Brouillon non envoyé");

fn describe(ui: &Ui, view: &View, thread: &Thread, row: &Row, pressed: &Response, whole: bool) {
    let unsent = view.store.unsent.contains(&thread.id).then(|| view.set.words.say(UNSENT));
    let says = || [&*state::tell(view.set, thread, row)].into_iter().chain(unsent).collect::<Vec<_>>().join("\n");
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(says()));
    let mut tip = Tooltip::for_enabled(pressed);
    tip.popup = tip.popup.align(RectAlign::RIGHT_START).gap(14.0);
    tip.show(|ui| {
        let title = if whole { String::new() } else { format!("{}\n", thread.title) };
        let branch = thread.branch.as_ref().map_or(String::new(), |branch| format!("\n{branch}"));
        ui.label(format!("{title}{}{branch}\n{}", model(view.store, thread), says()));
    });
}

/// What the list itself does not say of a conversation, asked once it is on screen.
fn ask(store: &Store, thread: &Thread, orders: &mut Vec<Order>) {
    if !store.pulls.contains_key(&thread.id) {
        orders.push(Order::Learn(thread.id));
    }
}

pub fn is_failing(thread: &Thread, number: u64) -> bool {
    let watch = thread.pull_request_watches.iter().find(|watch| watch.number == number);
    watch.and_then(|watch| watch.seen.as_ref()).is_some_and(|seen| seen.checks.failed > 0)
}

/// The name of what it runs on.
pub fn model<'a>(store: &'a Store, thread: &'a Thread) -> &'a str {
    let models = store.provider(&thread.provider_id).map_or(&[][..], |provider| &provider.models);
    let model = models.iter().find(|model| thread.model.as_ref().map_or(model.default, |id| *id == model.id));
    model.map_or_else(|| store.agent(&thread.provider_id), |model| &model.name)
}
