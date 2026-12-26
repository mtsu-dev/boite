//! What a person drags in the list: a conversation to another project or to the message box, or a project to another place
//! or category.

use super::{Sidebar, categories::placed};
use crate::{
    app::{Order, View},
    card::{self, tile},
    composer, logo,
    menu::moves_at_all,
    order::Card,
    row,
    texts::Text,
    theme::{FRAME_GAP, Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme},
};
use api::{ProjectId, ThreadId, moves, threads::Thread};
use egui::{
    Area, CursorIcon, DragAndDrop, Frame, Id, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

const HERE: Text = Text("Move the conversation to {}", "Déplacer la conversation vers {}");
const ANOTHER: Text = Text("Drop on another project", "Déposer sur un autre projet");
/// How near the end of the list it scrolls by itself, and how fast at most, in points a second.
const NEAR: f32 = 36.0;
const FAST: f32 = 900.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    Thread(ThreadId),
    Project(ProjectId),
}

/// Where it would land.
enum To {
    /// A conversation in a project.
    Project(ProjectId),
    /// A project before another one, or after it.
    Beside(ProjectId, bool),
    /// A project in a category, or in none.
    Category(Option<String>),
}

pub(super) struct Held {
    what: What,
    to: Option<To>,
    /// The projects as they are shown.
    order: Vec<ProjectId>,
    /// The message box knows of the conversation.
    shown: bool,
}

impl Held {
    /// The order once the project is put there, unless it is there already.
    fn moved(&self, target: ProjectId, after: bool) -> Option<Vec<ProjectId>> {
        let What::Project(source) = self.what else { return None };
        let mut order: Vec<_> = self.order.iter().copied().filter(|project| *project != source).collect();
        let at = order.iter().position(|project| *project == target)?;
        order.insert(at + usize::from(after), source);
        (order != self.order).then_some(order)
    }
}

impl Sidebar {
    /// Whether something is dragged, which Escape puts back where it was.
    pub fn is_dragged(&self) -> bool {
        self.held.is_some()
    }

    pub fn let_go(&mut self) {
        self.held = None;
    }

    /// Whether a person begins to drag what is drawn there next. It lies behind that and takes no focus, or Tab would come
    /// back to a row from its own buttons. Only under a mouse: a finger scrolls the list.
    pub(super) fn lifts(&self, ui: &Ui, view: &View, what: What, place: Rect) -> bool {
        let id = match what {
            What::Thread(thread) => row::id(thread).with("lift"),
            What::Project(project) => card::id(project).with("lift"),
        };
        if !ui.rect_contains_pointer(place) && !ui.ctx().is_being_dragged(id) {
            return false;
        }
        let can = match what {
            What::Thread(thread) => self.moves(view, thread) || composer::takes(view, thread),
            // The other orders place the projects themselves.
            What::Project(_) => self.kept.display.own_order && !self.kept.display.recent,
        };
        can && ui.interact(place, id, Sense::DRAG).drag_started_by(PointerButton::Primary)
    }

    /// Whether a conversation can go to another project, and the projects are there to take it.
    fn moves(&self, view: &View, thread: ThreadId) -> bool {
        let moves = |thread: &Thread| thread.project_id.is_some() && moves_at_all(thread);
        !self.kept.display.recent && view.store.thread(thread).is_some_and(moves)
    }

    pub(super) fn lift(&mut self, what: What) {
        self.held = Some(Held { what, to: None, order: Vec::new(), shown: false });
    }

    /// Looks again for where it would land, before the list is drawn. The message box takes a conversation as well: Escape
    /// is heard by what tells it.
    pub(super) fn drags(&mut self, ui: &Ui) {
        self.held.take_if(|held| held.shown && !DragAndDrop::has_any_payload(ui.ctx()));
        if let Some(held) = &mut self.held {
            if let What::Thread(thread) = held.what
                && !held.shown
                && ui.input(|input| input.pointer.is_decidedly_dragging())
            {
                DragAndDrop::set_payload(ui.ctx(), thread);
                held.shown = true;
            }
            let shown = self.listing.cards.iter().chain(&self.listing.idle);
            (held.order, held.to) = (shown.filter_map(|card| card.project).collect(), None);
        }
    }

    /// Takes what is dragged over the card of a project, and shows that it would.
    pub(super) fn over(&mut self, ui: &Ui, view: &View, card: &Card, place: Rect) {
        let moves = self.held.as_ref().is_some_and(|held| match held.what {
            What::Thread(thread) => self.moves(view, thread),
            What::Project(_) => true,
        });
        let Some((held, project)) = self.held.as_mut().filter(|_| moves).zip(card.project) else { return };
        // The line stands beside the card.
        let painter = ui.painter().with_clip_rect(ui.clip_rect().expand(FRAME_GAP));
        let at = ui.input(|input| input.pointer.latest_pos()).filter(|at| painter.clip_rect().contains(*at));
        let Some(at) = at else { return };
        let accent = view.set.theme.accent;
        match held.what {
            What::Thread(thread) if place.contains(at) => {
                if view.store.thread(thread).is_some_and(|thread| thread.project_id != Some(project)) {
                    painter.rect_stroke(place, RADIUS_LG, Stroke::new(2.0, accent), StrokeKind::Inside);
                    held.to = Some(To::Project(project));
                }
            }
            // The room between two cards is of the one above it.
            What::Project(_) if place.with_max_y(place.bottom() + FRAME_GAP).contains(at) => {
                let after = at.y > place.center().y;
                if held.moved(project, after).is_some() {
                    let line = if after { place.bottom() + FRAME_GAP / 2.0 } else { place.top() - FRAME_GAP / 2.0 };
                    let line = Rect::from_x_y_ranges(place.x_range(), line - 1.0..=line + 1.0);
                    painter.rect_filled(line, 1, accent);
                    held.to = Some(To::Beside(project, after));
                }
            }
            _ => {}
        }
    }

    /// The same for the name of a category.
    pub(super) fn over_category(&mut self, ui: &Ui, view: &View, id: Option<&str>, place: Rect) {
        let Some(held) = &mut self.held else { return };
        let What::Project(project) = held.what else { return };
        let is_there = view.store.project(project).is_some_and(|project| project.category.as_deref() == id);
        if !is_there && ui.rect_contains_pointer(place) {
            ui.painter().rect_stroke(place, RADIUS_LG, Stroke::new(2.0, view.set.theme.accent), StrokeKind::Inside);
            held.to = Some(To::Category(id.map(Into::into)));
        }
    }

    /// Draws what is dragged under the pointer, and puts it where the button is released.
    pub(super) fn drop_it(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(held) = &self.held else { return };
        let at = ui.input(|input| input.pointer.latest_pos().filter(|_| input.pointer.primary_down()));
        if let Some(at) = at {
            // A press alone moves nothing.
            if ui.input(|input| input.pointer.is_decidedly_dragging()) {
                ui.set_cursor_icon(CursorIcon::Grabbing);
                let to_box = matches!(held.what, What::Thread(thread) if composer::takes(view, thread)
                    && (at.x > self.kept.side() || !self.moves(view, thread)));
                ghost(ui, view, held, if to_box { composer::DROP } else { ANOTHER }, at);
            }
            return;
        }
        let Some(held) = self.held.take() else { return };
        let mut placed_in = |project_id, category: Option<&String>| {
            let known = view.store.project(project_id).and_then(|project| project.category.as_ref());
            if self.display().categories && known != category {
                orders.push(placed(project_id, category.cloned()));
            }
        };
        match (held.what, &held.to) {
            (What::Thread(thread_id), Some(To::Project(project))) => {
                let params = moves::MoveParams { thread_id, project_id: *project, stop_background: None };
                orders.push(Order::tell::<moves::Move>(params));
            }
            (What::Project(project), Some(To::Category(category))) => placed_in(project, category.as_ref()),
            (What::Project(project), Some(To::Beside(target, after))) => {
                placed_in(project, view.store.project(*target).and_then(|target| target.category.as_ref()));
                if let Some(order) = held.moved(*target, *after) {
                    (self.kept.order, self.made) = (order, None);
                }
            }
            _ => {}
        }
    }

    /// Brings what is beyond the end of the list while something is held there.
    pub(super) fn scrolls(&self, ui: &Ui, area: Rect) {
        let at = ui.input(|input| input.pointer.latest_pos()).filter(|at| self.held.is_some() && area.contains(*at));
        let Some(at) = at else { return };
        let deep = (NEAR - (at.y - area.top())).max(0.0) - (NEAR - (area.bottom() - at.y)).max(0.0);
        if deep != 0.0 {
            ui.scroll_with_delta(vec2(0.0, deep / NEAR * FAST * ui.input(|input| input.stable_dt.min(0.1))));
            ui.ctx().request_repaint();
        }
    }
}

/// Its name, and what comes of it there, or where else it can go.
fn ghost(ui: &Ui, view: &View, held: &Held, elsewhere: Text, at: Pos2) {
    let (set, theme) = (view.set, view.set.theme);
    let (name, said) = match held.what {
        What::Project(project) => (view.store.project(project).map(|project| &project.name), None),
        What::Thread(thread) => {
            let to = match &held.to {
                Some(To::Project(to)) => view.store.project(*to),
                _ => None,
            };
            let said = to.map_or_else(|| set.words.say(elsewhere).into(), |to| set.words.fill(HERE, &to.name));
            (view.store.thread(thread).map(|thread| &thread.title), Some(said))
        }
    };
    let Some(name) = name else { return };
    let area = Area::new(Id::unique("dragged")).order(egui::Order::Tooltip).interactable(false);
    area.fixed_pos(at + vec2(12.0, 8.0)).show(ui.ctx(), |ui| {
        Frame::popup(ui.style()).show(ui, |ui| {
            let name = set.line(name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), 260.0);
            let said = said.map(|said| set.line(said, Theme::text(Face::Text, TEXT_META, theme.muted), 260.0));
            let wide = said.as_ref().map_or(0.0, |said| said.size().x).max(name.size().x + 26.0);
            let tall = 22.0 + said.as_ref().map_or(0.0, |said| said.size().y);
            let place = ui.allocate_exact_size(vec2(wide, tall), Sense::hover()).0;
            let mark = pos2(place.left() + 9.0, place.top() + 11.0);
            match held.what {
                What::Project(project) => {
                    view.store.project(project).into_iter().for_each(|of| tile(ui, set, of, mark))
                }
                What::Thread(thread) => view.store.thread(thread).into_iter().for_each(|of| {
                    logo::show(ui, set, &of.provider_id, view.store.agent(&of.provider_id), mark, 14.0);
                }),
            }
            ui.painter().galley(pos2(place.left() + 26.0, mark.y - name.size().y / 2.0), name, theme.foreground);
            if let Some(said) = said {
                ui.painter().galley(pos2(place.left(), place.top() + 22.0), said, theme.muted);
            }
        });
    });
}
