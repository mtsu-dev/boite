//! The machines that the window speaks to. One is in front: its link and its store are those of the [`App`], and every
//! surface is drawn from them. The others are beside it, each with its own, and what they say is heard as soon.
//!
//! A machine is known by its seat: a project or a conversation can have the same id on two of them.

use super::{App, Order, Shown};
use crate::{
    ask::Ask,
    composer::Composer,
    desk::{
        away::Away,
        far::{self, Far, Way},
    },
    drafts::{Drafts, Wish},
    home,
    incidents::Register,
    kept::copy::Copy,
    link::Link,
    mochis::Sheet,
    notices::{Known, Looks},
    pages::Pages,
    panel::Panel,
    store::{Change, News, Store},
    terminal::Drawer,
    words::Words,
};
use api::{
    Empty, ThreadId,
    composer::Queued,
    group::{Get, Group, Machine},
};
use egui::Context;
use std::{collections::HashSet, iter::once, mem, path::Path, time::Instant};

/// Which machine. No number is given twice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Seat(u16);

/// This computer.
pub const HOME: Seat = Seat(0);

/// What the window has of a machine besides what it draws: that of the one in front is in the [`App`].
pub struct Side {
    seat: Seat,
    link: Link,
    store: Store,
    composer: Composer,
    panel: Panel,
    drawer: Drawer,
    pages: Pages,
    sheet: Option<Sheet>,
    early: Vec<(Shown, Box<Queued>, bool)>,
    stays: HashSet<String>,
    looks: Looks,
    known: Known,
}

#[derive(Default)]
pub(super) struct Hub {
    /// The one in front.
    pub(super) seat: Seat,
    pub(super) sides: Vec<Side>,
    /// The last number that was given.
    last: u16,
    /// What is done is about one that is not on screen.
    beside: bool,
    /// What is on screen meanwhile.
    over: Shown,
    /// Where that leads, once it is done.
    wanted: Option<(Seat, Shown)>,
    /// That is a project made for what the person writes.
    pub(super) begins: bool,
    /// The draft that goes to this project of another machine once the core here has written all of its files down.
    pub(super) handing: Option<(Seat, Shown, Wish)>,
    /// The group as this computer has it now, to follow.
    group: Option<Option<Group>>,
    /// It was heard: a machine that is not there is not one that is still to come.
    pub(super) grouped: bool,
    /// The conversations that are open side by side, on the machines there are now.
    pub(super) tabs: Vec<(Seat, ThreadId)>,
    /// Since when it goes back to where the last window was, until it is there or the person does something.
    pub(super) opens: Option<Instant>,
}

impl Hub {
    pub(super) fn stores<'a>(&'a self, front: &'a Store) -> impl Iterator<Item = &'a Store> + Clone {
        once(front).chain(self.sides.iter().map(|side| &side.store))
    }
}

impl Side {
    pub(super) const fn store(&self) -> (Seat, &Store) {
        (self.seat, &self.store)
    }

    pub(super) const fn known(&mut self) -> &mut Store {
        &mut self.store
    }

    /// Tries it now, when it was not reached yet.
    pub(super) fn again(&self) {
        if !self.store.connected && self.store.away == Away::Looking {
            self.link.restart();
        }
    }

    /// Before each frame, what the surfaces read of it that is not said by its core.
    fn name(&mut self, words: &'static Words) {
        home::name(&mut self.store.projects, words);
        self.store.unsent = self.composer.drafts.unsent();
        self.store.drafts = self.composer.drafts.entries();
    }

    /// After it, what is written there and not kept yet goes on.
    fn tend(&mut self, ctx: &Context, home: &Path) {
        if self.seat != HOME {
            let core = self.store.core.clone();
            self.store.copies(ctx, &self.link, || far::folder(home, &core));
        }
        self.store.shells.sweep();
        self.composer.keep(ctx, &self.link, Shown::Nothing);
        self.composer.tend(ctx, &self.link, Shown::Nothing);
    }
}

impl App {
    /// The number of conversations at work here, and not elsewhere, is what this computer leaves.
    pub(super) fn own(&self) -> &Store {
        let side = self.hub.sides.iter().find(|side| side.seat == HOME);
        side.map_or(&self.store, |side| &side.store)
    }

    pub(super) fn own_mut(&mut self) -> &mut Store {
        let side = self.hub.sides.iter_mut().find(|side| side.seat == HOME);
        side.map_or(&mut self.store, |side| &mut side.store)
    }

    /// The machines that answer, this computer or not, with the way to each.
    pub(super) fn linked(&self) -> impl Iterator<Item = (&Link, &Store)> {
        let sides = self.hub.sides.iter().map(|side| (&side.link, &side.store));
        once((&self.link, &self.store)).chain(sides).filter(|(_, store)| store.connected)
    }

    /// Does the same for all of them, the one in front first.
    pub(super) fn each(&mut self, mut act: impl FnMut(&mut Self)) {
        act(self);
        for seat in self.hub.sides.iter().map(|side| side.seat).collect::<Vec<_>>() {
            self.at(seat, &mut act);
        }
    }

    /// Does something for a machine as if it were in front, with nothing on screen. What that would show comes after.
    pub(super) fn at<T>(&mut self, seat: Seat, act: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if seat == self.hub.seat {
            return Some(act(self));
        }
        let at = self.hub.sides.iter().position(|side| side.seat == seat)?;
        self.turn(at);
        let (shown, beside) = (mem::take(&mut self.shown), mem::replace(&mut self.hub.beside, true));
        if !beside {
            self.hub.over = shown;
        }
        let done = act(self);
        self.turn(at);
        (self.shown, self.hub.beside) = (shown, beside);
        if !beside && let Some((seat, to)) = self.hub.wanted.take() {
            self.arrive(seat, to);
        }
        Some(done)
    }

    /// What the page that is left had asked, of whatever machine.
    pub(super) fn drop_pages(&mut self) {
        self.store.facts.drop_pages();
        self.hub.sides.iter_mut().for_each(|side| side.store.facts.drop_pages());
    }

    pub(super) fn drop_incidents(&mut self) {
        self.store.incidents = Register::default();
        self.hub.sides.iter_mut().for_each(|side| side.store.incidents = Register::default());
    }

    /// What is on screen, of whatever machine that is.
    pub(super) const fn on_screen(&self) -> Shown {
        if self.hub.beside { self.hub.over } else { self.shown }
    }

    /// What says something to this computer, whichever machine is in front.
    pub(super) fn newsman(&self) -> impl Fn(News) + Send + Sync + 'static {
        self.hub.sides.iter().find(|side| side.seat == HOME).map_or(&self.link, |side| &side.link).newsman()
    }

    /// Whether what is done is about a machine that is not on screen.
    pub(super) const fn is_beside(&self) -> bool {
        self.hub.beside
    }

    /// Puts what the window has of the one in front beside, and that one in its place.
    fn turn(&mut self, at: usize) {
        let Hub { seat, sides, .. } = &mut self.hub;
        let side = &mut sides[at];
        mem::swap(seat, &mut side.seat);
        mem::swap(&mut self.link, &mut side.link);
        mem::swap(&mut self.store, &mut side.store);
        mem::swap(&mut self.panel, &mut side.panel);
        mem::swap(&mut self.drawer, &mut side.drawer);
        mem::swap(&mut self.pages, &mut side.pages);
        mem::swap(&mut self.sheet, &mut side.sheet);
        mem::swap(&mut self.early, &mut side.early);
        mem::swap(&mut self.stays, &mut side.stays);
        mem::swap(&mut self.looks, &mut side.looks);
        mem::swap(&mut self.notices.known, &mut side.known);
        self.composer.trade(&mut side.composer);
        self.store.trade(&mut side.store);
    }

    /// Hears what the others say.
    pub(super) fn hear_beside(&mut self, ctx: &Context) {
        for seat in self.hub.sides.iter().map(|side| side.seat).collect::<Vec<_>>() {
            let Some(side) = self.hub.sides.iter().find(|side| side.seat == seat) else { continue };
            let news: Vec<News> = side.link.news.try_iter().collect();
            if !news.is_empty() {
                self.at(seat, |app| news.into_iter().for_each(|news| app.hear(ctx, news)));
            }
        }
    }

    pub(super) fn before_beside(&mut self) {
        self.hub.sides.iter_mut().for_each(|side| side.name(self.words));
    }

    pub(super) fn after_beside(&mut self, ctx: &Context) {
        self.hub.sides.iter_mut().for_each(|side| side.tend(ctx, &self.folder));
        if self.hub.seat != HOME {
            let core = self.store.core.clone();
            self.store.copies(ctx, &self.link, || far::folder(&self.folder, &core));
        }
    }

    /// Nobody has anything of theirs in front.
    pub(super) fn look_beside(&mut self, ctx: &Context) {
        for side in &mut self.hub.sides {
            side.looks.tend(ctx, &side.link, false, None, &side.store.unsent);
        }
    }

    /// Asks this computer which machines there are.
    pub(super) fn ask_group(&self) {
        if self.hub.seat == HOME {
            Ask::learn::<Get>(Empty {}).run(&self.link);
        }
    }

    pub(super) fn grouped(&mut self, group: &Option<Group>) {
        if self.hub.seat == HOME {
            self.hub.group = Some(group.clone());
        }
    }

    /// Goes to the machines that came, and lets go of those that left.
    pub(super) fn follow_group(&mut self, ctx: &Context) {
        let Some(group) = self.hub.group.take() else { return };
        let others = group.map_or_else(Vec::new, |mut group| {
            group.cores.retain(|core| core.core_id != group.own);
            group.cores
        });
        let is_there = |core: &str| others.iter().any(|other| other.core_id == core);
        let gone = |(seat, store): (Seat, &Store)| seat != HOME && !is_there(&store.core);
        if gone((self.hub.seat, &self.store)) {
            self.hub.opens = None;
            self.face(HOME);
            self.land();
        }
        for side in self.hub.sides.extract_if(.., |side| gone(side.store())) {
            far::forget(&self.folder, &side.store.core);
        }
        for machine in others {
            let mut known = self.hub.sides.iter_mut().map(|side| &mut side.store).chain(once(&mut self.store));
            let known = known.find(|store| store.core == machine.core_id);
            match known {
                Some(store) => store.known = Some(machine),
                None => drop(self.add(ctx, machine)),
            }
        }
        self.store.version += 1;
        self.hub.grouped = true;
    }

    pub(super) fn add(&mut self, ctx: &Context, machine: Machine) -> Option<Seat> {
        let wake = ctx.clone();
        let way = Way::Far(Far::new(self.folder.clone(), machine.core_id.clone()));
        let link = match Link::by(way, move || wake.request_repaint()) {
            Ok(link) => link,
            Err(error) => {
                self.store.problems.say(error.to_string());
                return None;
            }
        };
        link.speak(self.words);
        self.hub.last += 1;
        let mut composer = Composer::default();
        let own = far::folder(&self.folder, &machine.core_id);
        composer.drafts = own.as_deref().map_or_else(Drafts::default, Drafts::new);
        link.aside(move || match own.and_then(|folder| Copy::read(&folder)) {
            Some(copy) => Change::Copy(copy.into()).into(),
            None => News::Done,
        });
        let store = Store {
            core: machine.core_id.clone(),
            machine: machine.name.clone(),
            os: machine.os.clone().unwrap_or_default(),
            known: Some(machine),
            shells: link.shells.clone(),
            typed: self.store.typed.clone(),
            ..Store::default()
        };
        self.hub.sides.push(Side {
            seat: Seat(self.hub.last),
            link,
            store,
            composer,
            panel: Panel::default(),
            drawer: Drawer::default(),
            pages: Pages::default(),
            sheet: None,
            early: Vec::new(),
            stays: HashSet::new(),
            looks: Looks::default(),
            known: Known::default(),
        });
        Some(Seat(self.hub.last))
    }

    /// Puts another machine in front, with nothing of it on screen yet.
    pub(super) fn face(&mut self, seat: Seat) -> bool {
        if seat == self.hub.seat {
            return true;
        }
        let Some(at) = self.hub.sides.iter().position(|side| side.seat == seat) else { return false };
        self.go(Shown::Nothing);
        self.turn(at);
        self.timeline.leave();
        true
    }

    /// Goes there, on whatever machine it is.
    pub(super) fn head(&mut self, seat: Seat, to: Shown) {
        if self.hub.beside {
            self.hub.wanted = Some((seat, to));
            return;
        }
        self.hub.opens = None;
        let from = (self.hub.seat, self.shown);
        if from == (seat, to) || !self.hub.sides.iter().any(|side| side.seat == seat) && from.0 != seat {
            return;
        }
        // The settings are one place, whatever page they are on, and whatever machine they are of.
        if !matches!((self.shown, to), (Shown::Settings(_), Shown::Settings(_))) && !self.is_private(self.shown) {
            self.past.push(from);
        }
        self.future.clear();
        self.face(seat);
        self.go(to);
        self.land();
    }

    pub(super) fn visit(&mut self, to: Shown) {
        self.head(self.hub.seat, to);
    }

    pub(super) fn back(&mut self) {
        let here = (!self.is_private(self.shown)).then_some((self.hub.seat, self.shown));
        while let Some((seat, to)) = self.past.pop() {
            // The machine may have left the group.
            if self.face(seat) {
                self.hub.opens = None;
                self.future.extend(here);
                self.go(to);
                return self.land();
            }
        }
    }

    pub(super) fn forward(&mut self) {
        let here = (!self.is_private(self.shown)).then_some((self.hub.seat, self.shown));
        while let Some((seat, to)) = self.future.pop() {
            if self.face(seat) {
                self.past.extend(here);
                return self.go(to);
            }
        }
    }

    /// Does what a person asked for on this machine.
    pub(super) fn obey_at(&mut self, ctx: &Context, seat: Seat, order: Order) -> Option<()> {
        let goal = if let Order::Read(_, message) = &order { Some(*message) } else { None };
        let done = self.at(seat, |app| app.obey(ctx, order)).flatten();
        // What it opens may have been unread, and began there.
        self.timeline.goal = goal.or(self.timeline.goal);
        done
    }
}
