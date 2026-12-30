//! A conversation in the list: its provider, its name and how it stands, then on a second line, when there is something
//! to say, who has it in hand, where it is, its pull request and its branch.

mod end;
mod place;
mod quick;
mod swipe;

pub use end::is_out;

use crate::{
    app::{Order, Shown, View},
    cut, logo, menu,
    naming::{Named, Naming},
    order::{Row, State},
    phone,
    sheet::{Look, press},
    state,
    store::Store,
    tabs,
    texts::{DONE, MARK_DONE, Text},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, icon},
    titlebar::follow,
    undo,
};
use api::{ThreadId, threads::Thread};
use egui::{
    FontId, Id, Key, Modifiers, PointerButton, PointerState, Pos2, Rect, RectAlign, Response, Tooltip, Ui, UiBuilder,
    pos2, vec2,
};

const ACTIONS: Text = Text("Conversation actions", "Actions de la conversation");
const UNSENT: Text = Text("Unsent draft", "Brouillon non envoyé");
const LOW: f32 = 38.0;
const TALL: f32 = 66.0;
/// Where what a row says begins, after the mark of its provider.
const INSET: f32 = 31.0;
/// How far the pointer may go in a press for it to be one all the same, as egui has it.
const STILL: f32 = 6.0;

/// How high the row of a conversation is.
pub fn height(row: &Row, view: &View) -> f32 {
    (if row.is_tall(view) { TALL } else { LOW }) + phone::grown(view.set.ctx).0
}

/// What has the keyboard when it is on this row.
pub fn id(thread: ThreadId) -> Id {
    Id::unique(("row", thread))
}

/// The same for this one: a conversation that a mochi has in hand has a row under the mochi and one in its project.
pub fn id_of(row: &Row) -> Id {
    let id = id(row.thread);
    if row.desk { id.with("desk") } else { id }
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
    let Some(thread) = view.store.thread(row.thread) else {
        return false;
    };
    let can = phone::is_on(ui.ctx()) && !thread.archived && !thread.incognito;
    let by = if can { swipe::by(ui, row, rect) } else { 0.0 };
    if by == 0.0 {
        return drawn(ui, view, (thread, row, open), rect, naming, orders);
    }
    swipe::under(ui, view, thread, (row, rect, by), orders);
    let (seen, mut own) = (rect.with_max_x(rect.right() - by), Vec::new());
    let mut within = ui.new_child(UiBuilder::new().max_rect(rect));
    within.shrink_clip_rect(seen);
    let asked = drawn(&mut within, view, (thread, row, open), rect.translate(vec2(-by, 0.0)), naming, &mut own);
    // A tap on one that is open closes it, and does nothing else.
    if ui.input(|input| input.pointer.any_click()) && ui.rect_contains_pointer(seen) {
        swipe::close(ui);
        return false;
    }
    orders.append(&mut own);
    asked
}

fn drawn(
    ui: &mut Ui,
    view: &View,
    (thread, row, open): (&Thread, &Row, bool),
    rect: Rect,
    naming: &mut Option<Naming>,
    orders: &mut Vec<Order>,
) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let tall = row.is_tall(view);
    let (more, size) = phone::grown(view.set.ctx);
    let middle = rect.top() + if tall { 22.0 } else { 19.0 } + more / 2.0;
    let left = rect.left() + INSET;
    if let Some(name) = naming.as_mut().filter(|name| name.what == Named::Row(thread.id)) {
        let place = Rect::from_min_max(pos2(left, middle - 11.0), pos2(rect.right() - 8.0, middle + 11.0));
        if name.field(ui, set, place, FontId::proportional(size), orders) {
            *naming = None;
        }
        return false;
    }
    let on = view.shown == Shown::Thread(thread.id);
    if on {
        ui.painter().rect_filled(rect, RADIUS_MD, theme.active);
    }
    let id = id_of(row);
    // The sign of the pull request is small: with Alt, Enter on the row opens it.
    if let Some(pull) = view.store.pull(thread.id)
        && ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| input.consume_key(Modifiers::ALT, Key::Enter))
    {
        orders.push(Order::Visit(pull.url.clone()));
    }
    let pressed = press(ui, id, rect, &thread.title, Look::Bare, theme);
    let busy = is_pointed(ui, id, rect);
    let is_acted_on = has_menu(ui, id);
    if is_acted_on && !pressed.hovered() {
        // What the pointer leaves of its light is still there.
        let rest = 1.0 - crate::motion::lit(ui.ctx(), id);
        ui.painter().rect_filled(rect, RADIUS_MD, theme.hover.gamma_multiply(rest));
    }
    ask(view.store, thread, orders);

    logo::show(
        ui,
        set,
        &thread.provider_id,
        view.store.agent(&thread.provider_id),
        pos2(rect.left() + 14.0, middle),
        14.0,
    );
    let (asked, right) = end::crew(ui, view, thread, (row, open), pos2(rect.right() - 11.0, middle));
    let end = if busy {
        let at = if row.crew > 0 { right - vec2(14.0, 0.0) } else { right - vec2(8.0, 0.0) };
        if quick::are_asked(ui, thread, id) {
            quick::show(ui, view, (thread, id), at, orders)
        } else {
            actions(ui, view, thread, row, at, orders)
        }
    } else {
        let mut left = end::stands(ui, view, thread, row, right);
        if thread.pinned {
            left = end::sign(ui, set, id.with("pin"), (icon::PIN, theme.muted), (pos2(left - 12.0, middle), ""));
        }
        if !on && view.store.unsent.contains(&thread.id) {
            let (sign, said) = ((icon::PENCIL_LINE, theme.accent_text), set.words.say(UNSENT));
            left = end::sign(ui, set, id.with("unsent"), sign, (pos2(left - 12.0, middle), said));
        }
        left
    };
    let ink = if is_out(view) { theme.muted } else { theme.foreground };
    let title = Theme::text(if tall { Face::Title } else { Face::Text }, size, ink);
    let title = set.line(&thread.title, title, f32::INFINITY);
    // A title stands a little over the middle of its mark.
    let place = Rect::from_min_max(pos2(left, middle - 15.0), pos2(end - 6.0, middle + 13.0));
    let whole = cut::title(ui, title, place);
    if tall {
        place::show(ui, view, thread, row, rect, orders);
    }
    describe(ui, view, thread, row, &pressed, whole);
    menu::beside(ui, &pressed, |ui| menu::conversation(ui, view, thread, Named::Row(thread.id), orders));
    // Beside the one on screen, as a browser does.
    let beside = pressed.clicked() && ui.input(|input| input.modifiers.command);
    if tabs::can(thread) {
        crate::pan::keeps(&pressed);
    }
    if tabs::can(thread) && (beside || pressed.clicked_by(PointerButton::Middle)) {
        orders.push(Order::Tab(tabs::Wish::Open(view.seat, thread.id)));
        return asked;
    }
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
    let own = [id, id.with("more"), id.with("done"), id.with("work")];
    ui.rect_contains_pointer(rect) && !ui.input(|input| is_dragging(&input.pointer))
        || ui.memory(|memory| memory.focused()).is_some_and(|focused| own.contains(&focused))
        || has_menu(ui, id)
        || quick::is_used(ui, id)
}

/// Whether something is on its way with the pointer. A press that only lasts moves nothing, though egui takes one for a
/// drag: what it holds has to stay under it.
fn is_dragging(pointer: &PointerState) -> bool {
    let moved = pointer.press_origin().zip(pointer.latest_pos()).is_none_or(|(from, to)| from.distance(to) > STILL);
    pointer.is_decidedly_dragging() && moved
}

/// Whether its menu is open, under its button or under the pointer: it stays lit until it is closed.
fn has_menu(ui: &Ui, id: Id) -> bool {
    egui::Popup::is_id_open(ui.ctx(), id.with("more").with("popup")) || menu::is_beside(ui, id)
}

/// The two buttons that take the place of the state: done, when nothing goes on, and all that can be done.
fn actions(ui: &Ui, view: &View, thread: &Thread, row: &Row, at: Pos2, orders: &mut Vec<Order>) -> f32 {
    let (set, words, id) = (view.set, view.set.words, id_of(row));
    let more = menu::slight(ui, set, id.with("more"), at, (icon::MORE, 15.0), words.say(ACTIONS));
    menu::about(&more, &thread.title, |ui| menu::conversation(ui, view, thread, Named::Row(thread.id), orders));
    let next = at - vec2(32.0, 0.0);
    if thread.archived || row.state.is_busy() || row.state == State::Waits {
        let follows = follow::of_row(ui, view, thread, row, (id.with("work"), next), orders);
        return if follows { next.x } else { at.x } - 16.0;
    }
    let at = next;
    let done = menu::faint(ui, set, id.with("done"), at, (icon::CHECK, 14.0), words.say(MARK_DONE));
    if done.on_hover_text(menu::kept(view)).clicked() {
        orders.push(undo::put_away(view, thread, true));
    }
    at.x - 16.0
}

/// One of the subagents, under the row of the conversation it works for.
pub fn member(ui: &Ui, view: &View, (row, id): (&Row, Id), rect: Rect, orders: &mut Vec<Order>) {
    let (set, theme, middle) = (view.set, view.set.theme, rect.center().y);
    let Some(thread) = view.store.thread(row.thread) else {
        return;
    };
    let rect = rect.with_min_x(rect.left() + INSET - 8.0);
    let on = view.shown == Shown::Thread(thread.id);
    if on {
        ui.painter().rect_filled(rect, RADIUS_SM, theme.active);
    }
    let pressed = press(ui, id, rect, &thread.title, Look::Bare, theme);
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
    let place = Rect::from_min_max(pos2(rect.left() + 26.0, rect.top()), pos2(right - 8.0, rect.bottom()));
    let whole = cut::title(ui, title, place);
    describe(ui, view, thread, row, &pressed, whole);
    if pressed.clicked() {
        orders.push(Order::Show(Shown::Thread(thread.id)));
    }
}

/// What a row says at length: beside it once the pointer rests on it, and to a reader of the screen.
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
