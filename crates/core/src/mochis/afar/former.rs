//! What the Boite before this one knew of the mochis of other machines that look after the projects here, and of what
//! those here follow on other machines. No machine says again by itself what it said to that one.

use super::{
    There, VERSION,
    desk::{self, Place},
    here,
    news::{self, News},
    version,
    wire::{Card, Lease, Named, hidden},
};
use crate::{
    error::Result,
    mochis::Mochi,
    store::{Document, Tx},
};
use api::{MochiId, ThreadId, Time, mochis::Origin, residents::Row};
use serde::Deserialize;
use std::collections::BTreeMap;

/// All of it, by the machine that it is of.
pub struct Former {
    pub version: i64,
    pub leases: Vec<(String, Held)>,
    pub news: Vec<(String, Waiting)>,
    pub follows: Vec<(MochiId, String, Follow)>,
    /// What a mochi here took off its desk, and in which version.
    pub dropped: Vec<(MochiId, String, ThreadId, Option<i64>)>,
    pub projects: Vec<(String, Vec<Named>)>,
    pub mochis: Vec<(String, Card)>,
    pub leased: Vec<String>,
}

/// A mochi of another machine, and what it did here that its machine has not listed yet.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    #[serde(flatten)]
    lease: Lease,
    #[serde(default)]
    started: Vec<ThreadId>,
    #[serde(default)]
    pending_touches: Vec<Touch>,
}

#[derive(Deserialize)]
struct Touch {
    id: ThreadId,
    until: i64,
    v: Option<i64>,
}

/// Something that a mochi of another machine has yet to hear of.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    agent_id: MochiId,
    key: String,
    row: About,
    #[serde(flatten)]
    news: News,
}

#[derive(Deserialize)]
struct About {
    id: ThreadId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Follow {
    at: Time,
    origin: Origin,
    seen_at: Time,
    #[serde(default)]
    revision: i64,
    quiet: u32,
    row: Row,
}

impl Former {
    pub fn take_over(self, tx: &mut Tx) -> Result<()> {
        let last = self.version.max(tx.document(VERSION)?);
        tx.put_document(VERSION, &last)?;
        for (machine, Held { lease, started, pending_touches }) in self.leases {
            here::hold(tx, &machine, &lease)?;
            for thread in started {
                here::keep(tx, &machine, lease.agent_id, thread, here::FOR_GOOD, lease.v)?;
            }
            for Touch { id, until, v } in pending_touches {
                here::keep(tx, &machine, lease.agent_id, id, until, v.unwrap_or(lease.v))?;
            }
        }
        for (machine, Waiting { agent_id, key, row, news }) in self.news {
            news::keep(tx, &machine, agent_id, &key, row.id, &news)?;
        }
        self.dropped.into_iter().try_for_each(|(mochi, machine, thread, at)| {
            let gone = Some(at.map_or_else(|| version(tx), Ok)?);
            let (origin, since) = (Origin::Touched, tx.now);
            let place = Place { machine, origin, since, seen: since, revision: 0, row: hidden(thread), gone, quiet: 0 };
            put(tx, mochi, place)
        })?;
        self.follows.into_iter().try_for_each(|(mochi, machine, follow)| {
            let Follow { at: since, origin, seen_at: seen, revision, quiet, row } = follow;
            put(tx, mochi, Place { machine, origin, since, seen, revision, row: desk::fit(row), gone: None, quiet })
        })?;

        let mut there = BTreeMap::<String, There>::new();
        for (machine, projects) in self.projects {
            there.entry(machine).or_default().projects = projects;
        }
        for (machine, mochi) in self.mochis {
            there.entry(machine).or_default().mochis.push(mochi);
        }
        for machine in self.leased {
            there.entry(machine).or_default().leased = true;
        }
        there.into_iter().try_for_each(|(machine, there)| there.put(tx, machine))
    }
}

/// On the desk of a mochi that is here.
fn put(tx: &mut Tx, mochi: MochiId, place: Place) -> Result<()> {
    if tx.find::<Mochi>(mochi)?.is_some() { desk::put(tx, mochi, &place) } else { Ok(()) }
}
