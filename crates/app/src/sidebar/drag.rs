//! What a person drags in the list: a conversation to another project or to the message box, or a project to another place
//! or category.

use super::{
    Sidebar,
    categories::placed,
    ghost::{self, Ghost},
    line::Line,
    sorted::Sorted,
};
use crate::{
    app::{Order, Seat, View},
    card, composer,
    menu::{self, moves_at_all},
    order::{Card, is_same},
    row,
    store::Store,
    texts::Text,
    theme::{FRAME_GAP, RADIUS_LG, RADIUS_MD, Theme},
};
use api::{ProjectId, ThreadId, projects::Category, threads::Thread};
use egui::{
    CursorIcon, DragAndDrop, Id, Painter, PointerButton, Pos2, Rect, Sense, Shape, StrokeKind, Ui,
    epaint::{RoundedRect, tessellator::path::rounded_rectangle},
    vec2,
};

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
    /// A project before another one, or after it, in the category that this one is in.
    Beside(ProjectId, bool, Option<Category>),
    /// A project in a category, or in none.
    Category(Option<Category>),
}

pub(super) struct Held {
    what: What,
    /// The machine it is on.
    seat: Seat,
    to: Option<To>,
    /// The projects as they are shown.
    order: Vec<ProjectId>,
    /// It is on its way, and the message box knows of it when it is a conversation.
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

impl Held {
    /// Draws it under the pointer.
    fn ghost(&self, ui: &Ui, view: &View, elsewhere: Text, at: Pos2) {
        let taken = ui.ctx().read_response(self.what.lift());
        let ghost = match self.what {
            What::Thread(thread) => view.store.thread(thread).map(|thread| {
                let to = if let Some(To::Project(to)) = self.to { Some(to) } else { None };
                Ghost::Thread(thread, to, elsewhere)
            }),
            What::Project(project) => {
                view.store.project(project).map(|project| Ghost::Project(project, self.to.is_some()))
            }
        };
        ghost.into_iter().for_each(|one| ghost::show(ui, view, &one, taken.clone(), at));
    }
}

impl What {
    /// What a person takes it by.
    fn lift(self) -> Id {
        match self {
            Self::Thread(thread) => row::id(thread).with("lift"),
            Self::Project(project) => card::id(project).with("lift"),
        }
    }
}

impl Sidebar {
    /// Whether something is dragged, which Escape puts back where it was.
    pub fn is_dragged(&self) -> bool {
        self.held.is_some() || self.sorted.is_dragged() || self.mochis.is_dragged()
    }

    pub fn let_go(&mut self) {
        self.held = None;
        self.sorted = Sorted::default();
        self.mochis.let_go();
    }

    /// Whether a person begins to drag what is drawn there next. It lies behind that and takes no focus, or Tab would come
    /// back to a row from its own buttons. Only under a mouse: a finger scrolls the list.
    pub(super) fn lifts(&self, ui: &Ui, view: &View, (what, seat): (What, Seat), place: Rect) -> bool {
        let id = what.lift();
        if !ui.rect_contains_pointer(place) && !ui.ctx().is_being_dragged(id) {
            return false;
        }
        let Some(view) = &view.at(seat) else { return false };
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

    pub(super) fn lift(&mut self, (what, seat): (What, Seat)) {
        self.held = Some(Held { what, seat, to: None, order: Vec::new(), shown: false });
    }

    /// Looks again for where it would land, before the list is drawn. The message box takes a conversation as well: Escape
    /// is heard by what tells it.
    pub(super) fn drags(&mut self, ui: &Ui) {
        self.held.take_if(|held| {
            held.shown && matches!(held.what, What::Thread(_)) && !DragAndDrop::has_any_payload(ui.ctx())
        });
        if let Some(held) = &mut self.held {
            if let What::Thread(thread) = held.what
                && !held.shown
                && ui.input(|input| input.pointer.is_decidedly_dragging())
            {
                DragAndDrop::set_payload(ui.ctx(), (held.seat, thread));
                held.shown = true;
            }
            held.shown |=
                matches!(held.what, What::Project(_)) && ui.input(|input| input.pointer.is_decidedly_dragging());
            let shown = self.listing.cards.iter().chain(&self.listing.idle);
            (held.order, held.to) = (shown.filter_map(|card| card.project).collect(), None);
        }
    }

    /// Takes what is dragged over the card of a project, and shows that it would.
    pub(super) fn over(&mut self, ui: &Ui, view: &View, card: &Card, place: Rect) {
        let moves = self.held.as_ref().is_some_and(|held| match held.what {
            What::Thread(thread) => held.seat == card.seat && self.moves(view, thread),
            What::Project(_) => true,
        });
        let Some((held, project)) = self.held.as_mut().filter(|_| moves).zip(card.project) else { return };
        // The line stands beside the card.
        let painter = ui.painter().with_clip_rect(ui.clip_rect().expand(FRAME_GAP));
        let at = ui.input(|input| input.pointer.latest_pos()).filter(|at| painter.clip_rect().contains(*at));
        let Some(at) = at else { return };
        let theme = view.set.theme;
        match held.what {
            What::Thread(thread) if place.contains(at) => {
                if view.store.thread(thread).is_some_and(|thread| thread.project_id != Some(project)) {
                    takes(&painter, theme, place);
                    held.to = Some(To::Project(project));
                }
            }
            // The room between two cards is of the one above it.
            What::Project(_) if place.with_max_y(place.bottom() + FRAME_GAP).contains(at) => {
                let after = at.y > place.center().y;
                if held.moved(project, after).is_some() {
                    let line = if after { place.bottom() + FRAME_GAP / 2.0 } else { place.top() - FRAME_GAP / 2.0 };
                    let line = Rect::from_x_y_ranges(place.x_range().shrink(6.0), line - 1.0..=line + 1.0);
                    painter.rect_filled(line, 1, theme.foreground);
                    let own = view.store.project(project).and_then(|project| project.category.as_ref());
                    let own = view.store.categories.iter().find(|category| Some(&category.id) == own);
                    held.to = Some(To::Beside(project, after, own.cloned()));
                }
            }
            _ => {}
        }
    }

    /// How much of a card is seen: what is dragged leaves a faint one, and so do those that cannot take it.
    pub(super) fn shade(&self, view: &View, card: &Card) -> f32 {
        let Some((held, project)) = self.held.as_ref().filter(|held| held.shown).zip(card.project) else { return 1.0 };
        match held.what {
            What::Project(lifted) if lifted == project => 0.4,
            What::Thread(thread) if self.moves(view, thread) && !is_open_to(view, held, card, thread) => 0.6,
            _ => 1.0,
        }
    }

    /// Whether a project that is in a category is dragged: it can be put in none.
    pub(super) fn lifts_out(&self, view: &View) -> bool {
        self.held.as_ref().filter(|held| held.shown).is_some_and(|held| {
            let store = view.machines.store(held.seat);
            matches!(held.what, What::Project(project) if store.is_some_and(|store| !is_in(store, project, None)))
        })
    }

    /// Shows where a conversation can go, once its card is drawn.
    pub(super) fn offers(&self, ui: &Ui, view: &View, card: &Card, place: Rect) {
        if let Some(held) = self.held.as_ref().filter(|held| held.shown)
            && let What::Thread(thread) = held.what
            && !matches!(held.to, Some(To::Project(to)) if Some(to) == card.project)
            && is_open_to(view, held, card, thread)
            && self.moves(view, thread)
        {
            dashes(ui, view.set.theme, place, RADIUS_LG);
        }
    }

    /// The place a conversation leaves while it is dragged.
    pub(super) fn slot(&self, ui: &Ui, view: &View, line: &Line, place: Rect) {
        let lifted = self.held.as_ref().filter(|held| held.shown).map(|held| held.what);
        if matches!(line, Line::Row(row) if lifted == Some(What::Thread(row.thread))) {
            ui.painter().rect_filled(place, RADIUS_MD, view.set.theme.card.gamma_multiply(0.65));
            dashes(ui, view.set.theme, place, RADIUS_MD);
        }
    }

    /// The same for the name of a category.
    pub(super) fn over_category(&mut self, ui: &Ui, view: &View, category: Option<&Category>, place: Rect) {
        let Some(held) = &mut self.held else { return };
        let What::Project(project) = held.what else { return };
        let Some(store) = view.machines.store(held.seat) else { return };
        let is_there = is_in(store, project, category);
        if !is_there && ui.rect_contains_pointer(place) {
            takes(ui.painter(), view.set.theme, place);
            held.to = Some(To::Category(category.cloned()));
        }
    }

    /// Draws what is dragged under the pointer, and puts it where the button is released.
    pub(super) fn drop_it(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(held) = &self.held else { return };
        if view.on(held.seat, orders, |view, orders| self.drop_there(ui, view, orders)).is_none() {
            self.held = None;
        }
    }

    fn drop_there(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(held) = &self.held else { return };
        let at = ui.input(|input| input.pointer.latest_pos().filter(|_| input.pointer.primary_down()));
        if let Some(at) = at {
            // A press alone moves nothing.
            if ui.input(|input| input.pointer.is_decidedly_dragging()) {
                ui.set_cursor_icon(CursorIcon::Grabbing);
                let to_box = matches!(held.what, What::Thread(thread) if composer::takes(view, thread)
                    && (at.x > self.kept.side() || !self.moves(view, thread)));
                held.ghost(ui, view, if to_box { composer::DROP } else { ANOTHER }, at);
            }
            return;
        }
        let Some(held) = self.held.take() else { return };
        let mut placed_in = |project, category: Option<&Category>| {
            if self.display().categories && !is_in(view.store, project, category) {
                orders.push(placed(view.store, project, category));
            }
        };
        match (held.what, &held.to) {
            (What::Thread(thread), Some(To::Project(project))) => {
                orders.push(Order::Move(thread, menu::To::Project(*project)));
            }
            (What::Project(project), Some(To::Category(category))) => placed_in(project, category.as_ref()),
            (What::Project(project), Some(To::Beside(target, after, category))) => {
                placed_in(project, category.as_ref());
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

/// Whether the project of this card can take the conversation.
fn is_open_to(view: &View, held: &Held, card: &Card, thread: ThreadId) -> bool {
    let from = view.at(held.seat).and_then(|view| view.store.thread(thread)?.project_id);
    held.seat == card.seat && from.is_some() && from != card.project
}

/// What takes what is over it.
fn takes(painter: &Painter, theme: &Theme, place: Rect) {
    painter.rect(place, RADIUS_LG, theme.active, Theme::hairline(theme.muted), StrokeKind::Inside);
}

/// An edge that says something can be put there.
pub(super) fn dashes(ui: &Ui, theme: &Theme, place: Rect, round: u8) {
    let mut path = Vec::new();
    rounded_rectangle(&mut path, RoundedRect::new(place.shrink(0.5), f32::from(round)));
    path.extend(path.first().copied());
    ui.painter().extend(Shape::dashed_line(&path, Theme::hairline(theme.edge), 4.0, 3.0));
}

/// Whether a project is in this category, whatever that is called there.
fn is_in(store: &Store, project: ProjectId, category: Option<&Category>) -> bool {
    let own = store.project(project).and_then(|project| project.category.as_ref());
    let own = store.categories.iter().find(|one| Some(&one.id) == own);
    own.zip(category).map_or(own.is_none() && category.is_none(), |(own, category)| is_same(own, category))
}
