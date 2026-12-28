//! What a person let go goes into the place it was let go over, and waits there until the core has it so. Refused, or let
//! go over nothing, it goes back to the place it had.

use super::{
    Sidebar,
    categories::placed,
    drag::{ANOTHER, Held, To, What, is_in},
    ghost::{self, Ghost},
};
use crate::{
    app::{Order, Seat, View},
    composer,
    facts::Mark,
    menu,
    motion::{SLIDE, since},
    order::{Card, categories, key, slots},
    store::Store,
};
use api::{
    ProjectId,
    projects::{Category, OrderCategories, OrderParams},
};
use egui::{CursorIcon, Pos2, Ui};

/// How long it waits at its new place for the core, in seconds, before it goes back.
const WAITS: f64 = 3.0;

/// Where it goes, and what is kept once it is there.
#[derive(Default)]
pub(super) struct Goes {
    to: Option<To>,
    /// The order of all projects.
    projects: Option<Vec<ProjectId>>,
    /// The order of all categories, and what was kept of it before.
    categories: Option<(Vec<String>, Vec<String>)>,
    mark: Option<Mark>,
}

pub(super) struct Flight {
    pub what: What,
    pub seat: Seat,
    name: String,
    /// Where it lands. It goes home when that is nowhere, or once it is there for good.
    pub to: Option<To>,
    goes: Goes,
    from: Pos2,
    at: Pos2,
    wide: f32,
    began: Option<f64>,
    /// Where that is on screen, when it is in sight.
    lands: Option<Pos2>,
}

impl Flight {
    /// Nothing flies that was not on its way.
    pub fn of(held: Held, mut goes: Goes) -> Option<Self> {
        let (at, _, wide) = held.at?;
        let to = goes.to.take();
        Some(Self {
            what: held.what,
            seat: held.seat,
            name: held.name,
            to,
            goes,
            from: at,
            at,
            wide,
            began: None,
            lands: None,
        })
    }

    /// Whether the machine has it where it was put.
    fn is_there(&self, view: &View, sidebar: &Sidebar) -> bool {
        let Some(store) = view.machines.store(self.seat) else { return true };
        match (self.what, &self.to) {
            (What::Thread(thread), Some(To::Project(project))) => {
                store.thread(thread).is_none_or(|thread| thread.project_id == Some(*project))
            }
            (What::Project(project), Some(To::Category(to) | To::Beside(_, _, to))) => {
                !sidebar.display().categories || store.project(project).is_none() || is_in(store, project, to.as_ref())
            }
            (What::Category(_), Some(To::Among(..))) => {
                let machines = sidebar.machines(view);
                let known = categories(machines.iter().map(|(_, store)| *store), &sidebar.kept.category_order);
                let wanted = self.goes.categories.as_ref();
                wanted.is_none_or(|(wanted, _)| known.iter().map(|one| key(&one.name)).eq(wanted.iter().cloned()))
            }
            _ => true,
        }
    }
}

impl Sidebar {
    /// Where the place it goes to is drawn.
    pub(super) fn lands(&mut self, at: Option<Pos2>) {
        let flight = self.flight.as_mut().filter(|flight| at.is_some() && flight.to.is_some());
        flight.into_iter().for_each(|flight| flight.lands = at);
    }

    /// Where it is itself: it goes there when it has no other place to go to.
    pub(super) fn lies(&mut self, what: What, at: Pos2) {
        let flight = self.flight.iter_mut().filter(|flight| flight.what == what && flight.to.is_none());
        flight.for_each(|flight| flight.lands = Some(at));
    }

    /// A conversation let go over a card has that for its place until it has a row there.
    pub(super) fn lands_in(&mut self, project: ProjectId, at: Pos2) {
        if matches!(&self.flight, Some(Flight { to: Some(To::Project(to)), .. }) if *to == project) {
            self.lands(Some(at));
        }
    }

    /// The message box has it.
    pub fn is_taken(&mut self) {
        self.flight = None;
    }

    /// Another one is taken before this one was there.
    pub(super) fn arrives(&mut self) {
        if let Some(order) = self.flight.take().and_then(|flight| flight.goes.projects) {
            (self.kept.order, self.made) = (slots(&self.kept.order, &order), None);
        }
    }

    /// Before the list is made: once the core has it at its new place, so does the list.
    pub(super) fn settles(&mut self, ui: &Ui, view: &View) {
        let Some(mut flight) = self.flight.take() else { return };
        let (now, lands) = (ui.input(|input| input.time), flight.lands.take());
        let began = *flight.began.get_or_insert(now);
        if let Some(to) = &flight.to {
            let ends = began + f64::from(SLIDE) + WAITS;
            let refused = flight.goes.mark.and_then(|mark| view.machines.store(flight.seat)?.facts.taken(mark));
            if flight.is_there(view, self) {
                if let Some(order) = flight.goes.projects.take() {
                    self.kept.order = slots(&self.kept.order, &order);
                }
                if let Some(at) = lands.filter(|_| to.spot().is_some()) {
                    let is_under =
                        |card: &&Card| card.category.as_deref().is_some_and(|name| What::category(name) == flight.what);
                    let under = self.listing.cards.iter().filter(is_under).filter_map(|card| card.project);
                    self.slide.comes(flight.what.slides(), at.y, under.map(|project| What::Project(project).slides()));
                }
                (flight.to, self.made) = (None, None);
            } else if refused == Some(false) || now >= ends {
                if let Some((_, before)) = flight.goes.categories.take() {
                    (self.kept.category_order, self.made) = (before, None);
                }
                (flight.to, flight.from, flight.began) = (None, flight.at, Some(now));
            } else {
                ui.ctx().request_repaint_after_secs((ends - now) as f32);
            }
        }
        self.flight = Some(flight);
    }

    /// Draws what is dragged under the pointer, or on its way once the button is released.
    pub(super) fn drop_it(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) {
        let at = ui.input(|input| input.pointer.latest_pos().filter(|_| input.pointer.primary_down()));
        match at {
            Some(at) => {
                self.aimed(at);
                self.shows(ui, view, at);
            }
            None => {
                if let Some(at) = ui.input(|input| input.pointer.latest_pos()) {
                    self.aimed(at);
                }
                if let Some(held) = self.held.take() {
                    self.put(view, held, orders);
                }
            }
        }
        let Some(flight) = &mut self.flight else { return };
        let share = flight.began.map_or(0.0, |began| since(ui.ctx(), began));
        let is_home = flight.to.is_none() && (share >= 1.0 || flight.lands.is_none() && flight.began.is_some());
        if let Some(lands) = flight.lands {
            flight.at = flight.from.lerp(lands, share);
        }
        if is_home
            || !ghost_of(
                ui,
                view,
                (flight.what, flight.seat, &flight.name),
                None,
                (flight.at, flight.wide, 1.0 - share),
            )
        {
            self.flight = None;
            ui.ctx().request_repaint();
        }
        if share == 0.0 {
            ui.ctx().request_repaint();
        }
    }

    fn shows(&mut self, ui: &Ui, view: &View, at: Pos2) {
        let side = self.kept.side();
        let Some(held) = &self.held else { return };
        let Some(began) = held.since else { return };
        ui.set_cursor_icon(CursorIcon::Grabbing);
        let hint = view.at(held.seat).map(|view| {
            let to_box = matches!(held.what, What::Thread(thread) if composer::takes(&view, thread)
                && (at.x > side || !self.moves(&view, thread)));
            let to = if let Some(To::Project(to)) = held.to { Some(to) } else { None };
            (to, if to_box { composer::DROP } else { ANOTHER })
        });
        let (_, grip, wide) = held.at.unwrap_or_else(|| ghost::taken(ui, held.what.lift(), at));
        let place = at - grip;
        let ghost = (held.what, held.seat, &*held.name);
        let is_there = ghost_of(ui, view, ghost, hint, (place, wide, since(ui.ctx(), began)));
        // The others make room for it from the next frame on.
        if held.to != held.was {
            ui.ctx().request_repaint();
        }
        // What is held can go away with its machine.
        if !is_there {
            self.held = None;
        } else if let Some(held) = &mut self.held {
            held.at = Some((place, grip, wide));
        }
    }

    /// Puts it where it was let go, and has the core do so.
    fn put(&mut self, view: &View, held: Held, orders: &mut Vec<Order>) {
        let to = held.to.clone().filter(|_| held.since.is_some());
        let category = |to: &Option<Category>| to.as_ref().map(|to| key(&to.name)).unwrap_or_default();
        let into = match &to {
            Some(To::Category(to) | To::Beside(_, _, to)) => Some(category(to)),
            _ => None,
        };
        self.closes(&held, into.as_deref());
        let mut goes = Goes::default();
        let Some(store) = view.machines.store(held.seat) else { return };
        match (held.what, &to) {
            (What::Thread(thread), Some(To::Project(project))) => {
                orders.push(Order::Move(thread, menu::To::Project(*project)).on(held.seat));
            }
            (What::Project(project), Some(To::Category(to) | To::Beside(_, _, to)))
                if self.display().categories && !is_in(store, project, to.as_ref()) =>
            {
                let mark = *goes.mark.insert(Mark::next());
                orders.push(placed(store, project, to.as_ref(), Some(mark)).on(held.seat));
            }
            (What::Category(_), Some(To::Among(target, after))) => {
                if let Some(order) = held.sorted(target, *after) {
                    let before = self.sorts(view, &order, orders);
                    goes.categories = Some((order, before));
                }
            }
            _ => {}
        }
        if let Some(To::Beside(target, after, _)) = &to {
            goes.projects = held.moved(*target, *after);
        }
        goes.to = to;
        self.flight = Flight::of(held, goes);
    }

    /// Gives the categories this order, on every machine that is listed. Says what was kept of it before.
    pub(super) fn sorts(&mut self, view: &View, order: &[String], orders: &mut Vec<Order>) -> Vec<String> {
        arrange(order, &self.machines(view), orders);
        // One machine alone cannot say where its own stand among those of the others.
        let kept = slots(&self.kept.category_order, order);
        self.made = None;
        std::mem::replace(&mut self.kept.category_order, kept)
    }
}

/// Draws it there, as wide as it was and lifted that much. Says whether it still is.
fn ghost_of(
    ui: &Ui,
    view: &View,
    (what, seat, name): (What, Seat, &str),
    hint: Option<(Option<ProjectId>, crate::texts::Text)>,
    at: (Pos2, f32, f32),
) -> bool {
    let Some(view) = view.at(seat) else { return false };
    let ghost = match what {
        What::Thread(thread) => view.store.thread(thread).map(|thread| Ghost::Thread(thread, hint)),
        What::Project(project) => view.store.project(project).map(Ghost::Project),
        What::Category(_) => Some(Ghost::Category(name)),
    };
    ghost.iter().for_each(|ghost| ghost::show(ui, &view, ghost, at));
    ghost.is_some()
}

/// Every machine gives its own categories this order. One that it does not name comes after them.
fn arrange(order: &[String], machines: &[(Seat, &Store)], orders: &mut Vec<Order>) {
    for (seat, store) in machines {
        let place = |own: &&Category| order.iter().position(|one| *one == key(&own.name)).unwrap_or(order.len());
        let mut own: Vec<_> = store.categories.iter().collect();
        own.sort_by_key(place);
        if own.iter().zip(&store.categories).any(|(one, was)| one.id != was.id) {
            let category_ids = own.into_iter().map(|one| one.id.clone()).collect();
            orders.push(Order::tell::<OrderCategories>(OrderParams { category_ids }).on(*seat));
        }
    }
}
