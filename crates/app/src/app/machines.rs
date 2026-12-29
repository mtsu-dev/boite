//! The machines as a surface reads them, and how it draws something of another one than the one in front.

use super::{
    HOME, Order, Seat, Shown,
    hub::{Hub, Side},
    view::View,
};
use crate::{desk::away::Away, kept::Past, store::Store};
use api::{ThreadId, group};
use std::iter::once;

#[derive(Clone, Copy)]
pub struct Machines<'a> {
    pub front: Seat,
    store: &'a Store,
    shown: Shown,
    sides: &'a [Side],
    /// The machines in the order of the lists, and the categories as the person put them.
    order: &'a [Past],
    pub categories: &'a [String],
    /// The conversations that are open side by side.
    pub tabs: &'a [(Seat, ThreadId)],
}

/// How a machine is reached now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reached {
    Ready,
    Connecting,
    Offline,
    /// It turned this computer away.
    Refused,
    /// Its Boite is too far from this one.
    Apart,
}

impl Reached {
    pub(super) fn of(store: &Store) -> Self {
        match store.away {
            Away::Refused => Self::Refused,
            Away::Apart => Self::Apart,
            Away::Off | Away::Silent(_) | Away::Failed(_) | Away::Missing => Self::Offline,
            _ if store.connected => Self::Ready,
            Away::Looking | Away::Starting | Away::Importing | Away::Compacting => Self::Connecting,
        }
    }

    /// What is sent waits here, and nobody knows for how long.
    pub const fn is_away(self) -> bool {
        matches!(self, Self::Offline | Self::Refused | Self::Apart)
    }
}

impl<'a> Machines<'a> {
    pub(super) fn of(hub: &'a Hub, store: &'a Store, shown: Shown) -> Self {
        Self {
            front: hub.seat,
            store,
            shown,
            sides: &hub.sides,
            order: &hub.order,
            categories: &hub.categories,
            tabs: &hub.tabs,
        }
    }

    /// A window that has one machine.
    pub const fn alone(store: &'a Store) -> Self {
        Self { front: HOME, store, shown: Shown::Nothing, sides: &[], order: &[], categories: &[], tabs: &[] }
    }

    pub const fn is_several(&self) -> bool {
        !self.sides.is_empty()
    }

    /// What is on screen, of the one in front.
    pub const fn shown(self) -> Shown {
        self.shown
    }

    /// The one in front, then the others.
    pub fn stores(self) -> impl Iterator<Item = (Seat, &'a Store)> + Clone {
        once((self.front, self.store)).chain(self.sides.iter().map(Side::store))
    }

    /// As the person had them, then this computer and the others as they came, whichever is in front.
    pub fn all(self) -> Vec<(Seat, &'a Store)> {
        let mut all: Vec<_> = self.stores().collect();
        let place = |(seat, store): (Seat, &Store)| self.order.iter().position(|one| is_it(one, seat, store));
        all.sort_by_key(|one| (place(*one).unwrap_or(self.order.len()), one.0));
        all
    }

    /// Nothing for one that left.
    pub fn store(self, seat: Seat) -> Option<&'a Store> {
        self.stores().find(|(other, _)| *other == seat).map(|(_, store)| store)
    }

    /// Where the one that has this id sits.
    pub fn seat(self, core: &str) -> Option<Seat> {
        self.stores().find(|(_, store)| store.core == core).map(|(seat, _)| seat)
    }

    pub fn reached(self, seat: Seat) -> Reached {
        self.store(seat).map_or(Reached::Offline, Reached::of)
    }

    /// What the person calls it, or else its own name.
    pub fn name(self, seat: Seat) -> &'a str {
        let own = |store: &'a Store| store.known.as_ref().map_or(&*store.machine, |known| &*known.name);
        self.kept(seat, "name").or_else(|| self.store(seat).map(own)).unwrap_or_default()
    }

    /// The same for a sentence, which has to name something before it is known.
    pub fn called(self, seat: Seat) -> &'a str {
        let name = self.name(seat);
        if name.is_empty() { "Boite" } else { name }
    }

    /// What the person made of it in this window, if anything.
    pub fn kept(self, seat: Seat, what: &str) -> Option<&'a str> {
        let all = self.store.settings.get("window")?.get("machines")?;
        all.get(&self.store(seat)?.core)?.get(what)?.as_str().filter(|kept| !kept.is_empty())
    }

    /// The one of the group that has the mochis, when one was named.
    pub fn host(self) -> Option<Seat> {
        let group = self.stores().find_map(|(_, store)| store.facts.known::<group::Get>()?.as_ref())?;
        self.seat(group.bots_home.as_deref()?)
    }

    /// What an agent is called on one that has it.
    pub fn agent<'b>(self, id: &'b str) -> &'b str
    where
        'a: 'b,
    {
        self.stores().find_map(|(_, store)| store.provider(id)).map_or(id, |agent| &*agent.short_name)
    }

    /// Whether what stands in the list says which machine it is on: one that cannot be reached always does, and
    /// another than this computer once two of them answer.
    pub fn tells(self, seat: Seat) -> bool {
        self.is_several() && (self.reached(seat) != Reached::Ready || seat != HOME && self.are_two())
    }

    pub fn are_two(self) -> bool {
        self.stores().filter(|(_, store)| Reached::of(store) == Reached::Ready).nth(1).is_some()
    }
}

/// Whether a machine of the app before is this one. One that never said its key goes by its address, or by its name.
fn is_it(one: &Past, seat: Seat, store: &Store) -> bool {
    if seat == HOME || one.core.is_empty() && one.address.is_empty() {
        return seat == HOME && *one == Past::default();
    }
    let is_known = |known: &group::Machine| {
        let bare = |address: &str| address.trim_end_matches('/').to_lowercase();
        known.addresses.iter().any(|own| bare(own) == bare(&one.address)) || known.name == one.name
    };
    one.is(&store.core) || one.core.is_empty() && store.known.as_ref().is_some_and(is_known)
}

impl<'a> View<'a> {
    pub fn is_front(&self) -> bool {
        self.seat == self.machines.front
    }

    /// The same for another machine, where nothing is on screen. Nothing for one that left.
    pub fn at(&self, seat: Seat) -> Option<Self> {
        let of = self.machines;
        let shown = if seat == of.front { of.shown } else { Shown::Nothing };
        Some(View { store: of.store(seat)?, seat, shown, ..*self })
    }

    /// Draws something of a machine: what is asked for there goes to it.
    pub fn on<T>(
        &self,
        seat: Seat,
        orders: &mut Vec<Order>,
        draw: impl FnOnce(&Self, &mut Vec<Order>) -> T,
    ) -> Option<T> {
        if seat == self.seat {
            return Some(draw(self, orders));
        }
        let (view, from) = (self.at(seat)?, orders.len());
        let done = draw(&view, orders);
        let asked = orders.split_off(from);
        orders.extend(asked.into_iter().map(|order| order.on(seat)));
        Some(done)
    }
}

impl Order {
    /// The same on this machine. A tab says which one it is of.
    pub fn on(self, seat: Seat) -> Self {
        // What is named goes in the box on screen, wherever it is.
        if matches!(self, Self::On(..) | Self::Tab(..) | Self::Mention(_)) { self } else { Self::On(seat, self.into()) }
    }
}
