//! Whoever knocks and cannot say who they are: slowed down, then refused.
//!
//! The table never grows. Addresses that fall on the same place share its count, and which ones do is chance, drawn
//! anew every time the core starts.

use parking_lot::Mutex;
use std::{
    hash::{BuildHasher, RandomState},
    net::IpAddr,
    time::Duration,
};
use tokio::time::{Instant, sleep};

const PLACES: usize = 1024;
/// How many may be at the door at once and say nothing yet: from everywhere, and from one address.
const WAITING: usize = 32;
const WAITING_HERE: u8 = 8;
/// How many times one address may be wrong in a minute.
const REFUSED: u8 = 20;
const MEMORY: Duration = Duration::from_secs(60);
/// What each mistake adds to the wait for the next answer.
const DELAY: Duration = Duration::from_millis(50);

pub struct Strangers {
    chance: RandomState,
    places: Mutex<Places>,
}

struct Places {
    waiting: usize,
    all: Vec<Place>,
}

#[derive(Clone, Copy)]
struct Place {
    waiting: u8,
    refused: u8,
    since: Instant,
}

/// Someone at the door, until they are in or gone.
pub struct Knock {
    strangers: &'static Strangers,
    /// `None` for those a proxy on this machine brings without a word on where they come from. They all have its address,
    /// so the mistakes of one would close the door on everybody.
    place: Option<usize>,
}

impl Strangers {
    pub fn new() -> Self {
        let empty = Place { waiting: 0, refused: 0, since: Instant::now() };
        Self { chance: RandomState::new(), places: Mutex::new(Places { waiting: 0, all: vec![empty; PLACES] }) }
    }

    /// `None` when there are too many, or when this address was wrong too often.
    pub fn knock(&'static self, from: IpAddr) -> Option<Knock> {
        // A home has a whole /64 of IPv6.
        let from = from.to_canonical();
        let network = match from {
            IpAddr::V4(from) => u64::from(from.to_bits()),
            IpAddr::V6(from) => (from.to_bits() >> 64) as u64,
        };
        let place = (!from.is_loopback()).then(|| self.chance.hash_one(network) as usize % PLACES);
        let places = &mut *self.places.lock();
        if places.waiting >= WAITING {
            return None;
        }
        if let Some(place) = place {
            let here = &mut places.all[place];
            if here.since.elapsed() > MEMORY {
                here.refused = 0;
            }
            if here.waiting >= WAITING_HERE || here.refused >= REFUSED {
                return None;
            }
            here.waiting += 1;
        }
        places.waiting += 1;
        Some(Knock { strangers: self, place })
    }
}

impl Knock {
    /// Counts a mistake, and makes it wait for its answer.
    pub async fn refused(&self) {
        let Some(place) = self.place else { return };
        let refused = {
            let here = &mut self.strangers.places.lock().all[place];
            if here.refused == 0 {
                here.since = Instant::now();
            }
            here.refused = here.refused.saturating_add(1);
            here.refused
        };
        sleep(DELAY * u32::from(refused)).await;
    }
}

impl Drop for Knock {
    fn drop(&mut self) {
        let mut places = self.strangers.places.lock();
        places.waiting -= 1;
        if let Some(place) = self.place {
            places.all[place].waiting -= 1;
        }
    }
}
