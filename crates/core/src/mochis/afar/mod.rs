//! The mochis of one machine of the group and the projects of another.
//!
//! The machine that has the projects decides what such a mochi may do there: [`here`] is that end. The other one keeps
//! the [`desk`] of its mochi, tells that machine what stands on it (the [`leases`]) and asks it for all else
//! ([`there`]). What happens in a conversation that the mochi follows comes back as [`news`]. Leases and news wait for
//! the next visit of the machine they are for, so one that was off hears them once it is back.

mod desk;
pub mod former;
pub mod here;
mod leases;
mod news;
mod there;
pub mod wire;

pub use desk::{MOST, gather, give_back, hears, lines, of, paced, shown};
pub use leases::{changed, met, others, wards};
pub use news::{answered, asked, ended, is_followed, stir, stir_project, wants_permission};
pub use there::{act, answer, list, may_delegate, read, send, start, started_in, watch};

use crate::{
    App,
    error::{Error, Result, log},
    group::{self, Member},
    store::{Db, Document, Tx},
};
use api::ThreadId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// What a machine was told since this core started, and why it did not answer last.
#[derive(Default)]
pub struct Told {
    leases: Option<u64>,
    cards: Option<u64>,
    away: Option<String>,
}

/// What another machine said last of its projects and of its own mochis: the document `mochisThere/<core>`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct There {
    projects: Vec<wire::Named>,
    mochis: Vec<wire::Card>,
    /// It knows of some mochi here, and has to hear when none is left.
    leased: bool,
}

impl Document for There {
    const NAME: &'static str = "mochisThere";
    type Id = String;
}

const VERSION: &str = "mochisVersion";

/// Puts what this machine says in order: each is greater than the last, whatever the clock does.
fn version(tx: &mut Tx) -> Result<i64> {
    let version = tx.now.0.max(tx.document::<i64>(VERSION)? + 1);
    tx.put_document(VERSION, &version)?;
    Ok(version)
}

/// Whether a conversation is that of a mochi of its person, which looks after the projects.
pub fn is_personal(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(super::of_thread(db, thread)?.is_some_and(|mochi| mochi.profile.builtin.is_none()))
}

fn members(db: &Db) -> Result<Vec<Member>> {
    Ok(group::roster(db)?.iter().flat_map(group::Roster::members).cloned().collect())
}

/// The group is another one, or the core starts: whoever left it is forgotten, and nobody knows how things stand here.
pub fn settle(tx: &mut Tx) -> Result<()> {
    let ids: Vec<_> = members(tx)?.into_iter().map(|member| member.card.core_id).collect();
    let list = serde_json::to_string(&ids)?;
    for table in ["stewards", "stewards_desk", "stewards_news"] {
        tx.execute(&format!("DELETE FROM {table} WHERE machine NOT IN (SELECT value FROM json_each(?1))"), [&list])?;
    }
    for id in There::ids(tx)?.into_iter().filter(|id| !ids.contains(id)) {
        There::forget(tx, id)?;
    }
    tx.execute("UPDATE stewards_desk SET stale = 1", [])?;
    tx.then(move |app| {
        let mut peers = app.group.peers.lock();
        peers.iter_mut().filter(|(id, _)| !ids.contains(id)).for_each(|(_, peer)| peer.mochis = Told::default());
    });
    Ok(())
}

/// Whether something of all this waits for a machine.
pub fn waits(tx: &Tx, id: &str) -> Result<bool> {
    Ok(group::member(tx, id).is_ok() && (news::waits(tx, id)? || leases::wait(tx, tx.app, id)?))
}

pub async fn hand_over(app: &'static App, to: &Member) -> Result<()> {
    leases::hand_over(app, to).await?;
    news::hand_over(app, to).await
}

/// `bot.event`: what happened there in the conversations that the mochis here follow.
pub async fn heard(app: &'static App, from: Member, told: wire::Events) -> Result<Value> {
    if told.events.len() > MOST {
        return Err(Error::Invalid(format!("bot.event.events: expected at most {MOST} events")));
    }
    reached(app, &from.card.core_id, None)?;
    for event in told.events {
        // One that makes no sense does not keep the others from being heard.
        let heard = serde_json::from_value(event).map_err(Error::from);
        let heard = heard.and_then(|event| app.write(|tx| desk::heard(tx, &from, event, told.revision)));
        if let Err(error) = heard {
            log!("group: what {} says of a mochi: {error:?}", from.card.name);
        }
    }
    Ok(json!({ "ok": true }))
}

/// The owner of this machine let the mochis of the others in, or keeps them out from now on.
pub fn opened(tx: &mut Tx, is_open: bool) -> Result<()> {
    if !is_open {
        tx.execute("DELETE FROM stewards_news", [])?;
        return here::recall(tx, "groupBots was turned off on this machine");
    }
    tx.execute("UPDATE stewards_desk SET stale = 1", [])?;
    group::others(tx, tx.app)?.iter().try_for_each(|other| group::soon(tx, &other.card.core_id, Duration::ZERO))
}

/// That of another machine did.
pub fn allowed(tx: &mut Tx, there: &Member, is_open: bool) -> Result<()> {
    let id = &there.card.core_id;
    {
        let mut peers = tx.app.group.peers.lock();
        let told = &mut peers.entry(id.clone()).or_default().mochis;
        told.away = (!is_open).then(|| format!("{} turned groupBots off", there.card.name));
        if is_open {
            told.leases = None;
        }
    }
    tx.mochis_changed();
    if is_open { group::soon(tx, id, Duration::ZERO) } else { Ok(()) }
}

/// How the last request to a machine went.
fn reached(app: &'static App, id: &str, away: Option<String>) -> Result<()> {
    {
        let mut peers = app.group.peers.lock();
        let told = &mut peers.entry(id.into()).or_default().mochis;
        if told.away == away {
            return Ok(());
        }
        told.away = away;
    }
    app.write(|tx| {
        tx.mochis_changed();
        Ok(())
    })
}

/// Why a machine does not answer, if so.
fn unreachable(app: &App, id: &str) -> Option<String> {
    app.group.peers.lock().get(id).and_then(|peer| peer.mochis.away.clone())
}
