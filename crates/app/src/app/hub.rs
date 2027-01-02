//! The machines that the window speaks to. One is in front: its link and its store are those of the [`App`], and every
//! surface is drawn from them. The others are beside it, each with its own, and what they say is heard as soon.
//!
//! A machine is known by its seat: a project or a conversation can have the same id on two of them.

use super::{App, Machines, Order, Shown, standing, updating};
use crate::{
    ask::Ask,
    composer::Composer,
    desk::{
        away::Away,
        far::{self, Far, Way},
    },
    drafts::{Drafts, KNOWN, Wish},
    home,
    incidents::Register,
    kept::Past,
    link::Link,
    mochis::Sheet,
    notices::{Known, Looks},
    pages::Pages,
    panel::Panel,
    store::{News, Store},
    terminal::Drawer,
    voice::Dictation,
    words::Words,
};
use api::{
    Empty, ProjectId, ThreadId,
    composer::Queued,
    group::{Get, Group, Machine},
    threads::CreateParams,
};
use egui::{Context, Event, PointerButton};
use std::{collections::HashSet, iter::once, mem, path::Path};
use web_time::Instant;

/// Which machine. No number is given twice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Seat(u16);

/// How far back a person can step.
const TRAIL: usize = 100;

/// This computer.
pub const HOME: Seat = Seat(0);
#[cfg(test)]
pub const AWAY: Seat = Seat(1);

/// A machine that is beside the one in front.
pub struct Side {
    seat: Seat,
    link: Link,
    has: Has,
}

/// What the window has of one machine and of no other, besides the way to it. That of the one in front is in the
/// [`App`].
#[derive(Default)]
pub(super) struct Has {
    store: Store,
    composer: Composer,
    panel: Panel,
    drawer: Drawer,
    pages: Pages,
    sheet: Option<Sheet>,
    early: Vec<(Shown, Box<Queued>, bool)>,
    cut: Vec<(Shown, Box<Queued>, Option<Box<CreateParams>>)>,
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
    /// What this window keeps of the order of the machines, and of the categories.
    pub(super) order: Vec<Past>,
    pub(super) categories: Vec<String>,
    /// Since when it goes back to where the last window was, until it is there or the person does something.
    pub(super) opens: Option<Instant>,
    /// Where a notification that was pressed leads, on one of the machines here or on the one that the group calls so,
    /// and since when that is not known here.
    pub(super) pressed: Option<(Result<Seat, String>, Shown, Instant)>,
}

impl Hub {
    pub(super) fn stores<'a>(&'a self, front: &'a Store) -> impl Iterator<Item = &'a Store> + Clone {
        once(front).chain(self.sides.iter().map(|side| &side.has.store))
    }
}

impl Side {
    pub(super) const fn store(&self) -> (Seat, &Store) {
        (self.seat, &self.has.store)
    }

    pub(super) const fn known(&mut self) -> &mut Store {
        &mut self.has.store
    }

    /// Tries it now, when it was not reached yet.
    pub(super) fn again(&self) {
        if !self.has.store.connected && self.has.store.away == Away::Looking {
            self.link.restart();
        }
    }

    /// Has it look for what is newer, for a person who is back.
    pub(super) fn looks(&mut self) {
        updating::looks(&self.link, &mut self.has.store);
    }

    /// Before each frame, what the surfaces read of it that is not said by its core.
    fn name(&mut self, words: &'static Words) {
        home::name(&mut self.has.store.projects, words);
        self.has.store.unsent = self.has.composer.drafts.unsent();
        self.has.store.drafts = self.has.composer.drafts.entries();
    }

    /// What was written there goes to its core, and to the disk until it did.
    pub(super) fn keep(&mut self, ctx: &Context, home: &Path) {
        self.has.composer.keep(ctx, (&self.link, self.has.store.connected), Shown::Nothing);
        let now = self.has.composer.now(ctx);
        let file = standing::unsent(home, (self.seat, &self.has.store.core));
        self.has.composer.hold(ctx, now, (&self.link, !self.has.store.connected), file);
    }

    /// After it, what is written there and not kept yet goes on.
    fn tend(&mut self, ctx: &Context, home: &Path) {
        if let Some(folder) = standing::folder(home, (self.seat, &self.has.store.core)) {
            self.has.store.copies(ctx, &self.link, || Some(folder.clone()));
            self.has.store.ahead(ctx, &self.link, &folder);
        }
        self.has.store.shells.sweep();
        self.keep(ctx, home);
        self.has.composer.drafts.prepare(&self.link, &self.has.store, Shown::Nothing);
        self.has.composer.tend(ctx, &self.link, Shown::Nothing);
    }
}

impl App {
    /// The number of conversations at work here, and not elsewhere, is what this computer leaves.
    pub(super) fn own(&self) -> &Store {
        let side = self.hub.sides.iter().find(|side| side.seat == HOME);
        side.map_or(&self.store, |side| &side.has.store)
    }

    pub(super) fn own_mut(&mut self) -> &mut Store {
        let side = self.hub.sides.iter_mut().find(|side| side.seat == HOME);
        side.map_or(&mut self.store, |side| &mut side.has.store)
    }

    /// The machines that answer, this computer or not, with the way to each.
    pub(super) fn linked(&self) -> impl Iterator<Item = (&Link, &Store)> {
        let sides = self.hub.sides.iter().map(|side| (&side.link, &side.has.store));
        once((&self.link, &self.store)).chain(sides).filter(|(_, store)| store.connected)
    }

    /// The way to those of them that are not in front.
    pub(super) fn beside(&self) -> impl Iterator<Item = &Link> {
        self.hub.sides.iter().filter(|side| side.has.store.connected).map(|side| &side.link)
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

    /// Begins the conversations whose first prompt waited for its files in a box that is not in view, on whatever machine.
    /// Whoever left it stays where they are.
    pub(super) fn begin_waiting(&mut self, ctx: &Context) {
        let beside = self.hub.sides.iter().filter(|side| side.has.composer.begins()).map(|side| side.seat);
        for seat in once(self.hub.seat).chain(beside).collect::<Vec<_>>() {
            self.at(seat, |app| {
                while let Some((shown, prompt)) = app.composer.goes(true) {
                    app.stays.insert(prompt.id.clone());
                    app.obey(ctx, Order::Send(shown, prompt.into(), false));
                }
            });
        }
    }

    /// What the page that is left had asked, of whatever machine.
    pub(super) fn drop_pages(&mut self) {
        self.store.facts.drop_pages();
        self.hub.sides.iter_mut().for_each(|side| side.has.store.facts.drop_pages());
    }

    pub(super) fn drop_incidents(&mut self) {
        self.store.incidents = Register::default();
        self.hub.sides.iter_mut().for_each(|side| side.has.store.incidents = Register::default());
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
        let mut sides = mem::take(&mut self.hub.sides);
        let side = &mut sides[at];
        mem::swap(&mut self.hub.seat, &mut side.seat);
        mem::swap(&mut self.link, &mut side.link);
        self.trade(&mut side.has);
        self.hub.sides = sides;
    }

    fn trade(&mut self, other: &mut Has) {
        mem::swap(&mut self.store, &mut other.store);
        mem::swap(&mut self.panel, &mut other.panel);
        mem::swap(&mut self.drawer, &mut other.drawer);
        mem::swap(&mut self.pages, &mut other.pages);
        mem::swap(&mut self.sheet, &mut other.sheet);
        mem::swap(&mut self.early, &mut other.early);
        mem::swap(&mut self.cut, &mut other.cut);
        mem::swap(&mut self.stays, &mut other.stays);
        mem::swap(&mut self.looks, &mut other.looks);
        mem::swap(&mut self.notices.known, &mut other.known);
        self.composer.trade(&mut other.composer);
        self.store.trade(&mut other.store);
    }

    /// What the window has of a machine at the other end of this link that said nothing yet.
    fn blank(&self, link: &Link, drafts: Drafts) -> Has {
        let store = Store {
            afar: true,
            shells: link.shells.clone(),
            typed: self.store.typed.clone(),
            materials: self.desk.glass.offers(),
            ..Store::default()
        };
        let mut has = Has { store, ..Has::default() };
        has.composer.drafts = drafts;
        has
    }

    /// This window is of another machine than before, by the same link: it lets go of all that it has of that one, as of
    /// one that left. What was not sent there is on the disk by now.
    #[cfg(any(test, target_os = "android"))]
    pub(super) fn begins_elsewhere(&mut self) {
        let mut drafts = mem::take(&mut self.composer.drafts);
        drafts.begins_elsewhere(&standing::own(&self.folder));
        self.link.shells.clear();
        let mut has = self.blank(&self.link, drafts);
        // The number of a list is never one that a surface was drawn from. What is written in the panel is kept by its
        // conversation, whatever machine that is on.
        (has.store.version, has.store.aside) = (self.store.version + 1, self.store.aside.clone());
        self.trade(&mut has);
        // Whoever goes back or answers a question would find the other machine there.
        self.past.clear();
        self.future.clear();
        (self.sure, self.due, self.offered, self.search) = (None, None, None, None);
        (self.folders, self.imports, self.merging, self.afresh) = Default::default();
        (self.sidebar.later, self.sidebar.leaving) = Default::default();
        (self.looked, self.large, self.visit, self.sidebar.kept.last) = (None, None, None, None);
        (self.hub.handing, self.hub.pressed, self.hub.opens, self.hub.grouped) = (None, None, None, false);
        #[cfg(target_os = "android")]
        crate::browser::handed(|handed| handed.departs(self.hub.seat));
        self.go(Shown::Nothing);
        if !self.hub.beside {
            self.timeline.leave();
        }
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

    /// Closes the microphones of the others. What was said is written all the same.
    pub(super) fn rest_beside(&mut self) {
        self.hub.sides.iter_mut().for_each(|side| side.has.composer.cover(&side.link));
    }

    /// Whether somebody is recorded for a box, of any machine and wherever they look.
    pub fn records(&self, ctx: &Context) -> bool {
        let now = ctx.input(|input| input.time);
        let boxes = self.hub.sides.iter().map(|side| &side.has.composer).chain([&self.composer]);
        boxes.filter_map(|one| one.voice.as_ref()).any(|voice| voice.records(now))
    }

    /// Has the frame show what is being said to another machine. One dictation shows at a time: that whose microphone is
    /// open, then that of the machine in front.
    pub(super) fn lend_voice(&mut self) {
        let is_open = |voice: &Option<Dictation>| voice.as_ref().is_some_and(Dictation::is_open);
        let voices = self.hub.sides.iter_mut().map(|side| (side.seat, &mut side.has.composer.voice));
        let out = voices.filter(|(_, voice)| voice.as_ref().is_some_and(Dictation::is_out));
        let Some((seat, voice)) = out.max_by_key(|(_, voice)| is_open(voice)) else { return };
        let shown = self.shown;
        if is_open(voice) || !self.composer.voice.as_ref().is_some_and(|own| own.is_out() || own.is_of(shown)) {
            self.composer.guest = voice.take().map(|voice| (seat, voice));
        }
    }

    /// Gives it back once the frame is drawn.
    pub(super) fn return_voice(&mut self) {
        let Some((seat, voice)) = self.composer.guest.take() else { return };
        if let Some(side) = self.hub.sides.iter_mut().find(|side| side.seat == seat) {
            side.has.composer.voice = Some(voice);
        }
    }

    pub(super) fn before_beside(&mut self) {
        self.hub.sides.iter_mut().for_each(|side| side.name(self.words));
        let kept = &self.sidebar.kept;
        self.hub.categories.clone_from(&kept.category_order);
        let order = kept.machine_order.as_deref().unwrap_or_default();
        if self.hub.order != order {
            self.hub.order = order.to_vec();
        }
    }

    pub(super) fn after_beside(&mut self, ctx: &Context) {
        for side in &mut self.hub.sides {
            side.tend(ctx, &self.folder);
            side.has.composer.drafts.trouble(self.words).into_iter().for_each(|why| self.store.problems.say(why));
        }
        self.keep_front(ctx);
    }

    /// Nobody has anything of theirs in front.
    pub(super) fn look_beside(&mut self, ctx: &Context) {
        for side in &mut self.hub.sides {
            side.has.looks.tend(ctx, &side.link, false, None, &side.has.store.unsent);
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
        let own = self.own().core.clone();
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
        for mut side in self.hub.sides.extract_if(.., |side| gone(side.store())) {
            // It has yet to take some of what was written there, and may come back.
            side.has.composer.drafts.leave();
            #[cfg(target_os = "android")]
            crate::browser::handed(|handed| handed.departs(side.seat));
            let file = standing::unsent(&self.folder, (side.seat, &side.has.store.core));
            let known = side.has.composer.drafts.knows_no_more();
            // A phone that is of that machine itself now has taken up what was there.
            if own != side.has.store.core {
                // One that was being written would come back once the folder went.
                if let Some(file) = file.as_ref().map(|file| file.with_file_name(KNOWN)) {
                    side.link.later(move || async move {
                        let _ = known.write(&file).await;
                        News::Inside
                    });
                }
                side.has.composer.hold_last(&side.link, file);
                far::forget(&self.folder, &side.has.store.core);
            }
        }
        for machine in others {
            let mut known = self.hub.sides.iter_mut().map(|side| &mut side.has.store).chain(once(&mut self.store));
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
        let seat = Seat(self.hub.last);
        let own = far::folder(&self.folder, &machine.core_id);
        let drafts = own.as_deref().map_or_else(Drafts::default, Drafts::new);
        standing::recall(&link, &self.folder, (seat, &machine.core_id), &drafts);
        let mut has = self.blank(&link, drafts);
        has.store.core.clone_from(&machine.core_id);
        has.store.machine.clone_from(&machine.name);
        has.store.os = machine.os.clone().unwrap_or_default();
        has.store.known = Some(machine);
        self.hub.sides.push(Side { seat, link, has });
        Some(seat)
    }

    /// Puts another machine in front, with nothing of it on screen yet.
    pub(super) fn face(&mut self, seat: Seat) -> bool {
        if seat == self.hub.seat {
            return true;
        }
        let Some(at) = self.hub.sides.iter().position(|side| side.seat == seat) else { return false };
        // A question is about what was in front: its answer would go to the other machine.
        self.sure = None;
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
        (self.hub.opens, self.hub.pressed) = (None, None);
        let from = (self.hub.seat, self.shown);
        if from == (seat, to) || !self.hub.sides.iter().any(|side| side.seat == seat) && from.0 != seat {
            return;
        }
        if !self.is_private(self.shown) {
            self.past.push(from);
            let over = self.past.len().saturating_sub(TRAIL);
            self.past.drain(..over);
        }
        self.future.clear();
        self.face(seat);
        self.go(to);
        self.land();
    }

    /// The machine that has it: the one in front, unless it does not know this conversation and another one does. What
    /// names a conversation may have come from any of them.
    pub(super) fn holder(&self, to: Shown) -> Seat {
        let elsewhere = |thread| {
            let has = |store: &Store| store.thread(thread).is_some();
            // One that is away is still gone to when nobody else has it: the window says so, and opens it once it is back.
            let others = self.hub.sides.iter().filter(|side| has(&side.has.store));
            if has(&self.store) { None } else { others.min_by_key(|side| !side.has.store.connected) }
        };
        to.thread().and_then(elsewhere).map_or(self.hub.seat, |side| side.seat)
    }

    pub(super) fn visit(&mut self, to: Shown) {
        self.head(self.hub.seat, to);
    }

    /// Whether a person can come back there: the machine may have left the group, and what was there may be gone.
    fn is_there(&self, (seat, shown): (Seat, Shown)) -> bool {
        let machines = Machines::of(&self.hub, &self.store, self.shown);
        let Some(store) = machines.store(seat) else { return false };
        let has = |project: ProjectId| store.project(project).is_some();
        match shown {
            // Before it says what it has, nothing is known to be gone.
            _ if !store.listed => true,
            Shown::Thread(thread) => store.thread(thread).is_some(),
            _ => shown.draft().flatten().is_none_or(has),
        }
    }

    /// Leaves the settings for what was on screen before them. A step back leads to them again.
    pub(super) fn leave_pages(&mut self) {
        let is_page = |to: Shown| matches!(to, Shown::Settings(_));
        let before = self.past.iter().rev().copied().find(|place| !is_page(place.1) && self.is_there(*place));
        let (seat, to) = before.unwrap_or((self.hub.seat, Shown::Nothing));
        self.head(seat, to);
    }

    pub(super) fn back(&mut self) {
        self.walk(false);
    }

    pub(super) fn forward(&mut self) {
        self.walk(true);
    }

    /// To the nearest place that way that is still there. Those that are gone are forgotten.
    fn walk(&mut self, forth: bool) {
        let from = (self.hub.seat, self.shown);
        let here = (!self.is_private(self.shown)).then_some(from);
        while let Some(place) = if forth { self.future.pop() } else { self.past.pop() } {
            // Where a page was left for a box that is not used up, the same place may come twice.
            if place == from || !self.is_there(place) || !self.face(place.0) {
                continue;
            }
            self.hub.opens = None;
            if forth { &mut self.past } else { &mut self.future }.extend(here);
            self.go(place.1);
            return self.land();
        }
    }

    /// The two buttons of a mouse that walk through what was on screen. A page of the web under the pointer took its own.
    pub(super) fn steps(&mut self, ctx: &Context) {
        let pressed = |event: &Event| match event {
            Event::PointerButton { button: PointerButton::Extra1, pressed: false, .. } => Some(false),
            Event::PointerButton { button: PointerButton::Extra2, pressed: false, .. } => Some(true),
            _ => None,
        };
        let ways: Vec<_> = ctx.input(|input| input.events.iter().filter_map(pressed).collect());
        for forth in ways {
            self.walk(forth);
            ctx.request_repaint();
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
