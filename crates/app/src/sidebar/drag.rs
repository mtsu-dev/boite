//! What a person drags in the list: a conversation to another project or to the message box, a project to another place or
//! category, a category to another place. The three move alike: what is held follows the pointer, the others make room for
//! it, and it goes into its place once it is let go, or back to the one it had.

use super::{
    Sidebar,
    flight::{Flight, Goes},
    ghost,
    line::Line,
};
use crate::{
    app::{Seat, View},
    card, composer,
    menu::moves_at_all,
    motion::{SLIDE, glide},
    order::{Card, is_same, key},
    row,
    store::Store,
    texts::Text,
    theme::{FRAME_GAP, RADIUS_LG, RADIUS_MD, Theme},
};
use api::{ProjectId, ThreadId, projects::Category, threads::Thread};
use egui::{
    DragAndDrop, Event, Id, Painter, PointerButton, Pos2, Rect, Sense, Shape, StrokeKind, Ui, Vec2,
    epaint::{RoundedRect, tessellator::path::rounded_rectangle},
    vec2,
};

pub(super) const ANOTHER: Text = Text("Drop on another project", "Déposer sur un autre projet");
/// How near the end of the list it scrolls by itself, and how fast at most, in points a second.
const NEAR: f32 = 40.0;
const FAST: f32 = 900.0;
/// How long something is held over a closed category before that opens, in seconds.
const OPENS: f64 = 0.7;
/// How much is seen of what is held elsewhere.
const FAINT: f32 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum What {
    Thread(ThreadId),
    Project(ProjectId),
    /// By its name, whatever machines have it.
    Category(Id),
}

/// Where it would land.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum To {
    /// A conversation in a project.
    Project(ProjectId),
    /// A project before another one, or after it, in the category that this one is in.
    Beside(ProjectId, bool, Option<Category>),
    /// A project in a category, or in none.
    Category(Option<Category>),
    /// A category before the one of this name, or after it.
    Among(String, bool),
}

impl To {
    /// What it would stand beside, and whether after it.
    pub fn spot(&self) -> Option<(What, bool)> {
        match self {
            Self::Beside(project, after, _) => Some((What::Project(*project), *after)),
            Self::Among(name, after) => Some((What::category(name), *after)),
            Self::Project(_) | Self::Category(_) => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Shown {
    /// The projects as they are shown, each with its category.
    pub projects: Vec<(ProjectId, Option<String>)>,
    /// The names of the categories.
    pub categories: Vec<String>,
}

pub(super) struct Held {
    pub what: What,
    /// The machine it is on.
    pub seat: Seat,
    /// What a category is called.
    pub name: String,
    pub to: Option<To>,
    /// Where it would have landed in the frame before: the others made room for it there.
    pub was: Option<To>,
    /// Something under the pointer said where it lands, or that it stays. Between two things it is where it was.
    heard: bool,
    pub shown: Shown,
    /// Since when it is on its way. A press alone moves nothing, and tells the message box of nothing.
    pub since: Option<f64>,
    /// Where it is drawn, how far from its corner it was taken, and how wide it is.
    pub at: Option<(Pos2, Vec2, f32)>,
    /// The closed category it is over, and since when.
    over: Option<(String, f64)>,
    waits: Option<(String, f64)>,
    /// Those that opened under it, which close again unless it lands there.
    pub opened: Vec<String>,
}

impl Held {
    fn is(&self, what: What) -> bool {
        self.what == what && self.since.is_some()
    }

    /// The order of all projects once this one is put there, even when they are shown so already: they are shown by
    /// category, and it may be kept behind those of the one it goes to.
    pub fn moved(&self, target: ProjectId, after: bool) -> Option<Vec<ProjectId>> {
        let What::Project(source) = self.what else { return None };
        let all = self.shown.projects.iter().map(|(project, _)| *project);
        placed(&all.collect::<Vec<_>>(), &source, &target, after)
    }

    /// The same for the categories, by their names.
    pub fn sorted(&self, target: &String, after: bool) -> Option<Vec<String>> {
        let is_held = |name: &&String| What::category(name) == self.what;
        let source = self.shown.categories.iter().find(is_held)?.clone();
        beside(&self.shown.categories, &source, target, after)
    }

    /// Where a project lands beside this one, when that changes anything. After one is before the next of its category, or
    /// the others would make room twice.
    fn aims(&self, target: ProjectId, after: bool) -> Option<(ProjectId, bool)> {
        let What::Project(source) = self.what else { return None };
        let of = |project| self.shown.projects.iter().find(|(one, _)| *one == project).map(|(_, category)| category);
        let same = self.shown.projects.iter().filter(|(_, category)| Some(category) == of(target));
        let same: Vec<_> = same.map(|(project, _)| *project).collect();
        let (target, after) = nearest(&same, target, after);
        let stays = of(source) == of(target) && beside(&same, &source, &target, after).is_none();
        (target != source && !stays).then_some((target, after))
    }
}

/// The one after this one stands there too.
fn nearest<T: Clone + PartialEq>(all: &[T], target: T, after: bool) -> (T, bool) {
    let next = all.iter().skip_while(|one| **one != target).nth(1).filter(|_| after);
    next.map_or((target, after), |next| (next.clone(), false))
}

/// The order once one stands before another, or after it.
fn placed<T: Clone + PartialEq>(all: &[T], source: &T, target: &T, after: bool) -> Option<Vec<T>> {
    let mut order: Vec<_> = all.iter().filter(|one| *one != source).cloned().collect();
    let at = order.iter().position(|one| one == target)?;
    order.insert(at + usize::from(after), source.clone());
    Some(order)
}

/// The same, unless it does already.
fn beside<T: Clone + PartialEq>(all: &[T], source: &T, target: &T, after: bool) -> Option<Vec<T>> {
    placed(all, source, target, after).filter(|order| order != all)
}

impl What {
    pub fn category(name: &str) -> Self {
        Self::Category(Id::unique(("category", key(name))))
    }

    /// What a person takes it by.
    pub fn lift(self) -> Id {
        match self {
            Self::Thread(thread) => row::id(thread).with("lift"),
            Self::Project(project) => card::id(project).with("lift"),
            Self::Category(name) => name.with("lift"),
        }
    }

    /// What it goes by when the list slides.
    pub fn slides(self) -> Id {
        Id::unique(("slides", self))
    }
}

impl Sidebar {
    /// Whether something is dragged, which Escape puts back where it was.
    pub fn is_dragged(&self) -> bool {
        self.held.is_some() || self.mochis.is_dragged()
    }

    pub fn let_go(&mut self) {
        if let Some(held) = self.held.take() {
            self.closes(&held, None);
            self.flight = Flight::of(held, Goes::default());
        }
        self.mochis.let_go();
    }

    /// The categories that opened under what was held close again, but for this one.
    pub(super) fn closes(&mut self, held: &Held, but: Option<&str>) {
        self.kept.shut.extend(held.opened.iter().filter(|name| Some(&***name) != but).cloned());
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
            What::Project(_) | What::Category(_) => self.kept.display.own_order && !self.kept.display.recent,
        };
        let can = can && !ui.input(egui::InputState::any_touches);
        can && ui.interact(place, id, Sense::DRAG).drag_started_by(PointerButton::Primary)
    }

    /// Whether a conversation can go to another project, and the projects are there to take it.
    pub(super) fn moves(&self, view: &View, thread: ThreadId) -> bool {
        let moves = |thread: &Thread| thread.project_id.is_some() && moves_at_all(thread);
        !self.kept.display.recent && view.store.thread(thread).is_some_and(moves)
    }

    pub(super) fn lift(&mut self, (what, seat): (What, Seat), name: &str) {
        self.arrives();
        self.held = Some(Held {
            what,
            seat,
            name: name.into(),
            to: None,
            was: None,
            heard: false,
            shown: Shown::default(),
            since: None,
            at: None,
            over: None,
            waits: None,
            opened: Vec::new(),
        });
    }

    /// Looks again for where it would land, before the list is drawn. The message box takes a conversation as well: Escape
    /// is heard by what tells it.
    pub(super) fn drags(&mut self, ui: &Ui) {
        let (now, moves) = ui.input(|input| (input.time, input.pointer.is_decidedly_dragging()));
        // A window that is left while something is held may never hear that it was let go.
        let is_left = ui.input(|input| input.events.iter().any(|event| matches!(event, Event::WindowFocused(false))));
        let is_told = |held: &Held| held.since.is_none() || !matches!(held.what, What::Thread(_));
        if self.held.as_ref().is_some_and(|held| is_left || !is_told(held) && !DragAndDrop::has_any_payload(ui.ctx())) {
            self.let_go();
        }
        if self.held.is_some() || self.flight.is_some() {
            self.stirs = now + 2.0 * f64::from(SLIDE);
        }
        let Some(held) = &mut self.held else { return };
        if held.since.is_none() && moves {
            held.since = Some(now);
            if let What::Thread(thread) = held.what {
                DragAndDrop::set_payload(ui.ctx(), (held.seat, thread));
            }
        }
        (held.was, held.heard, held.waits) = (held.to.take(), false, held.over.take());
        let shown = self.listing.cards.iter().chain(&self.listing.idle);
        held.shown.projects =
            shown.filter_map(|card| card.project.map(|project| (project, card.category.clone()))).collect();
    }

    /// Where it lands once it is let go now: between two things that say nothing, the last place that one of them said.
    pub(super) fn aimed(&mut self, at: Pos2) {
        if let Some(held) = &mut self.held
            && !held.heard
            && self.place.is_some_and(|place| place.contains(at))
        {
            held.to.clone_from(&held.was);
        }
    }

    /// The pointer, while something on its way is over the list.
    fn above(&self, ui: &Ui) -> Option<Pos2> {
        self.held.as_ref().filter(|held| held.since.is_some())?;
        ui.input(|input| input.pointer.latest_pos()).filter(|at| self.place.is_some_and(|place| place.contains(*at)))
    }

    /// Takes what is dragged over the card of a project. The room beside it is of the card too.
    pub(super) fn over(&mut self, ui: &Ui, view: &View, card: &Card, (place, whole): (Rect, Rect)) {
        let Some((at, project)) = self.above(ui).filter(|at| whole.contains(*at)).zip(card.project) else { return };
        let moves = self.held.as_ref().is_some_and(
            |held| matches!(held.what, What::Thread(thread) if held.seat == card.seat && self.moves(view, thread)),
        );
        let Some(held) = &mut self.held else { return };
        match held.what {
            What::Thread(thread) if moves && place.contains(at) => {
                held.heard = true;
                if view.store.thread(thread).is_some_and(|thread| thread.project_id != Some(project)) {
                    takes(ui.painter(), view.set.theme, place);
                    held.to = Some(To::Project(project));
                }
            }
            What::Project(_) => {
                held.heard = true;
                if let Some((target, after)) = held.aims(project, at.y > place.center().y) {
                    let own = view.store.project(project).and_then(|project| project.category.as_ref());
                    let own = view.store.categories.iter().find(|category| Some(&category.id) == own);
                    held.to = Some(To::Beside(target, after, own.cloned()));
                }
            }
            _ => {}
        }
    }

    /// The same for a category among the others.
    pub(super) fn among(&mut self, ui: &Ui, name: &str, (place, whole): (Rect, Rect)) {
        let Some(at) = self.above(ui).filter(|at| whole.contains(*at)) else { return };
        let Some(held) = self.held.as_mut().filter(|held| matches!(held.what, What::Category(_))) else { return };
        held.heard = true;
        let (target, after) = nearest(&held.shown.categories, name.to_string(), at.y > place.center().y);
        if held.sorted(&target, after).is_some() {
            held.to = Some(To::Among(target, after));
        }
    }

    /// What the others make room beside.
    fn spot(&self) -> Option<(What, bool)> {
        let held = self.held.as_ref().and_then(|held| held.was.as_ref());
        held.or_else(|| self.flight.as_ref()?.to.as_ref())?.spot()
    }

    /// How much room there is before this one, or after it.
    pub(super) fn gap(&self, ui: &Ui, spot: (What, bool)) -> f32 {
        if ui.input(|input| input.time) > self.stirs {
            return 0.0;
        }
        let room = if self.spot() == Some(spot) { ghost::TALL + FRAME_GAP } else { 0.0 };
        glide(ui.ctx(), Id::unique(("room", spot)), room)
    }

    /// Shows the place it would take in that room, and says where that is.
    pub(super) fn room(&self, ui: &Ui, view: &View, spot: (What, bool), place: Rect) -> Option<Pos2> {
        (self.spot() == Some(spot)).then(|| {
            slot(ui, view.set.theme, place, RADIUS_LG);
            place.min
        })
    }

    /// How much of a card is seen: what is dragged leaves a faint one, and so do those that cannot take it.
    pub(super) fn shade(&self, view: &View, card: &Card) -> f32 {
        let Some(project) = card.project else { return 1.0 };
        if self.is_lifted(What::Project(project)) {
            return FAINT;
        }
        match self.held.as_ref().filter(|held| held.since.is_some()).map(|held| (held, held.what)) {
            Some((held, What::Thread(thread))) if self.moves(view, thread) && !is_open_to(view, held, card, thread) => {
                0.6
            }
            _ => 1.0,
        }
    }

    pub(super) fn faint(&self, category: What) -> f32 {
        if self.is_lifted(category) { FAINT } else { 1.0 }
    }

    /// Whether it is held, or on its way to where it was let go.
    fn is_lifted(&self, what: What) -> bool {
        self.held.as_ref().is_some_and(|held| held.is(what))
            || self.flight.as_ref().is_some_and(|flight| flight.what == what)
    }

    /// Whether a project that is in a category is dragged: it can be put in none.
    pub(super) fn lifts_out(&self, view: &View) -> bool {
        let held = self.held.as_ref().filter(|held| held.since.is_some()).map(|held| (held.what, held.seat));
        let lands = self.flight.as_ref().filter(|flight| flight.to == Some(To::Category(None)));
        held.or(lands.map(|flight| (flight.what, flight.seat))).is_some_and(|(what, seat)| {
            let store = view.machines.store(seat);
            matches!(what, What::Project(project) if store.is_some_and(|store| !is_in(store, project, None)))
        })
    }

    /// Shows where a conversation can go, once its card is drawn.
    pub(super) fn offers(&self, ui: &Ui, view: &View, card: &Card, place: Rect) {
        if let Some(held) = self.held.as_ref().filter(|held| held.since.is_some())
            && let What::Thread(thread) = held.what
            && !matches!(held.to, Some(To::Project(to)) if Some(to) == card.project)
            && is_open_to(view, held, card, thread)
            && self.moves(view, thread)
        {
            dashes(ui, view.set.theme, place, RADIUS_LG);
        }
    }

    /// The place a conversation leaves while it is dragged, and where that is.
    pub(super) fn leaves(&self, ui: &Ui, view: &View, line: &Line, place: Rect) -> Option<(What, Pos2)> {
        let Line::Row(row) = line else { return None };
        let what = What::Thread(row.thread);
        self.is_lifted(what).then(|| {
            slot(ui, view.set.theme, place, RADIUS_MD);
            (what, place.min)
        })
    }

    /// The same for the name of a category. A closed one opens after a moment under what is held there.
    pub(super) fn over_category(
        &mut self,
        ui: &Ui,
        view: &View,
        (category, open): (Option<&Category>, bool),
        place: Rect,
    ) {
        let name = category.map(|category| key(&category.name)).unwrap_or_default();
        if let Some(To::Category(to)) = self.flight.as_ref().and_then(|flight| flight.to.as_ref())
            && to.as_ref().map(|to| key(&to.name)).unwrap_or_default() == name
        {
            self.lands(Some(place.min));
        }
        if self.above(ui).is_none_or(|at| !place.contains(at)) {
            return;
        }
        let Some(held) = self.held.as_mut().filter(|held| !matches!(held.what, What::Category(_))) else { return };
        if !open {
            let now = ui.input(|input| input.time);
            let since = held.waits.take().filter(|(one, _)| *one == name).map_or(now, |(_, since)| since);
            if now - since >= OPENS {
                self.kept.shut.remove(&name);
                held.opened.push(name);
                ui.ctx().request_repaint();
            } else {
                held.over = Some((name, since));
                ui.ctx().request_repaint_after_secs((since + OPENS - now) as f32);
            }
        }
        let What::Project(project) = held.what else { return };
        held.heard = true;
        if view.machines.store(held.seat).is_some_and(|store| !is_in(store, project, category)) {
            takes(ui.painter(), view.set.theme, place);
            held.to = Some(To::Category(category.cloned()));
        }
    }

    /// Brings what is beyond the end of the list while something is held there, or past it.
    pub(super) fn scrolls(&self, ui: &Ui, area: Rect) {
        let on = self.held.as_ref().is_some_and(|held| held.since.is_some());
        let at = ui.input(|input| input.pointer.latest_pos()).filter(|at| on && area.x_range().contains(at.x));
        let Some(at) = at else { return };
        let deep = (NEAR - (at.y - area.top())).clamp(0.0, NEAR) - (NEAR - (area.bottom() - at.y)).clamp(0.0, NEAR);
        if deep != 0.0 && self.has_more(deep > 0.0) {
            ui.scroll_with_delta(vec2(0.0, deep / NEAR * FAST * ui.input(|input| input.stable_dt.min(0.1))));
            ui.ctx().request_repaint();
        }
    }

    /// Whether some of the list is out of sight above, or below: at its end nothing moves any more.
    fn has_more(&self, above: bool) -> bool {
        let (over, under) = self.hidden;
        (if above { over } else { under }) > 0.5
    }
}

/// Whether the project of this card can take the conversation.
fn is_open_to(view: &View, held: &Held, card: &Card, thread: ThreadId) -> bool {
    let from = view.at(held.seat).and_then(|view| view.store.thread(thread)?.project_id);
    held.seat == card.seat && from.is_some() && from != card.project
}

/// A place that something left, or that it takes.
fn slot(ui: &Ui, theme: &Theme, place: Rect, round: u8) {
    if place.height() > 1.0 {
        ui.painter().rect_filled(place, round, theme.card.gamma_multiply(0.65));
        dashes(ui, theme, place, round);
    }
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
pub(super) fn is_in(store: &Store, project: ProjectId, category: Option<&Category>) -> bool {
    let own = store.project(project).and_then(|project| project.category.as_ref());
    let own = store.categories.iter().find(|one| Some(&one.id) == own);
    own.zip(category).map_or(own.is_none() && category.is_none(), |(own, category)| is_same(own, category))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(source: ProjectId, projects: &[(ProjectId, &str)]) -> Held {
        let projects = projects.iter().map(|(project, name)| (*project, Some(name.to_string()))).collect();
        Held {
            what: What::Project(source),
            seat: Seat::default(),
            name: String::new(),
            to: None,
            was: None,
            heard: false,
            shown: Shown { projects, categories: Vec::new() },
            since: Some(0.0),
            at: None,
            over: None,
            waits: None,
            opened: Vec::new(),
        }
    }

    #[test]
    fn a_project_lands_beside_one_of_another_category_even_when_the_order_of_all_stays() {
        let [one, two, three] = [ProjectId::new(), ProjectId::new(), ProjectId::new()];
        let all = [(one, "work"), (two, "play"), (three, "play")];
        // It stands before that one already, but in another category.
        assert_eq!(held(one, &all).moved(two, false), Some(vec![one, two, three]), "it is kept so all the same");
        assert_eq!(held(one, &all).aims(two, false), Some((two, false)));
        // After one is before the next.
        assert_eq!(held(one, &all).aims(two, true), Some((three, false)));
        assert_eq!(held(one, &all).aims(three, true), Some((three, true)));
        // Where it is already, nothing makes room.
        for (target, after) in [(two, false), (two, true), (three, false)] {
            assert_eq!(held(two, &all).aims(target, after), None, "{after}");
        }
        assert_eq!(held(two, &all).aims(three, true), Some((three, true)));
    }
}
