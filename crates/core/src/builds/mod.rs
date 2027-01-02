//! The machines of a group that run each other's builds.
//!
//! Boite decides nothing of a build: the program `fleet` of each machine does, and it needs a way to the others. Here is
//! that way. A machine whose owner [has it take part](Settings::group_builds) says so to the others, this core writes
//! those that do in a [list](list) that the fleet reads if it does too, and what the fleet then starts,
//! `boite builds link`, becomes a [stream](link) between the two, made of [frames](wire) that only they can read, which
//! ends at the [socket](fleet) of the fleet there.

mod fleet;
mod link;
mod list;
mod runs;
pub mod wire;

pub use fleet::is_here as has_fleet;
pub use link::{NEAR, ROUTE, accept, near};
pub use runs::Watch;

use crate::{
    App,
    error::{Error, Result, log},
    group::{
        self, Member,
        ask::{self, SettingChanged},
    },
    keys, policy,
    router::Routes,
    settings::{settings, there::Stand},
    store::{Db, Tx},
};
use api::{
    builds::{Builds, Lender, List, Runs},
    policy::Rule,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tokio::sync::watch;

pub use link::{Open, Opened, open};

/// What the other machines said last of themselves.
const DOCUMENT: &str = "builds.lenders";

/// What is known only while the core runs.
#[derive(Default)]
pub struct Live {
    tickets: Mutex<link::Tickets>,
    /// Rung by [`look_again`].
    changed: watch::Sender<()>,
    pub watch: Mutex<Watch>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    lends: bool,
    able: bool,
}

impl Said {
    /// A Boite that says nothing of a fleet is one that uses none.
    fn of(there: &Stand) -> Self {
        Self { lends: there.value, able: there.able == Some(true) }
    }
}

type Lenders = BTreeMap<String, Said>;

pub fn routes(routes: &mut Routes) {
    routes.read::<List>(|view, _| {
        let said: Lenders = view.document(DOCUMENT)?;
        let machines = group::others(view, view.app)?.into_iter().map(|member| {
            let (core_id, name) = (member.card.core_id, member.card.name);
            let why = match said.get(&core_id) {
                Some(Said { able: false, .. }) => Some("it has no fleet".to_string()),
                Some(Said { lends: false, .. }) => {
                    Some("its owner has not turned on Builds between machines there".into())
                }
                Some(_) => None,
                None => Some("it has not said so yet: it is off, or its Boite is too old".into()),
            };
            Lender { core_id, name, lends: why.is_none(), why }
        });
        Ok(Builds { fleet: has_fleet(), lends: lends(view)?, machines: machines.collect() })
    });
    routes.call::<Runs, _>(runs::of);
}

/// Whether this machine takes part: its builds may go to the others.
fn shares(db: &Db) -> Result<bool> {
    Ok(settings(db)?.group_builds && !policy::forbids(Rule::NetworkGroups) && keys::check().is_ok())
}

/// Whether the others may use this machine.
fn lends(db: &Db) -> Result<bool> {
    Ok(has_fleet() && shares(db)?)
}

/// The switch of this machine moved: the streams that it does not allow any more end, its fleet finds the others or
/// does not any more, and they are to hear of it.
pub fn moved(tx: &mut Tx) -> Result<()> {
    list::write(tx)?;
    for other in group::others(tx, tx.app)? {
        group::call(tx, &other.card.core_id)?;
    }
    tx.then(look_again);
    Ok(())
}

/// Something moved that an open stream goes by: each looks whether it may go on.
pub fn look_again(app: &App) {
    app.builds.changed.send_replace(());
}

/// Another machine says how its own stands.
pub fn told(tx: &mut Tx, there: &Member, now: &Stand) -> Result<()> {
    let mut said: Lenders = tx.document(DOCUMENT)?;
    let now = Said::of(now);
    if said.insert(there.card.core_id.clone(), now) != Some(now) {
        tx.put_document(DOCUMENT, &said)?;
        list::write(tx)?;
    }
    Ok(())
}

/// Machines came or went: what one that is out said counts for nothing.
pub fn settle(tx: &mut Tx) -> Result<()> {
    let ids: Vec<_> = group::others(tx, tx.app)?.into_iter().map(|member| member.card.core_id).collect();
    let mut said: Lenders = tx.document(DOCUMENT)?;
    let before = said.len();
    said.retain(|id, _| ids.contains(id));
    if said.len() != before {
        tx.put_document(DOCUMENT, &said)?;
    }
    list::write(tx)?;
    tx.then(move |app| {
        let mut peers = app.group.peers.lock();
        peers.iter_mut().filter(|(id, _)| !ids.contains(id)).for_each(|(_, peer)| peer.builds = None);
        drop(peers);
        look_again(app);
    });
    Ok(())
}

/// Whether a machine is still to hear how the switch of this one stands.
pub fn waits(tx: &Tx, id: &str) -> Result<bool> {
    let told = tx.app.group.peers.lock().get(id).and_then(|peer| peer.builds);
    Ok(group::member(tx, id).is_ok() && told != Some(lends(tx)?))
}

pub async fn hand_over(app: &'static App, to: &Member) -> Result<()> {
    let id = &to.card.core_id;
    let (lends, value) = app.read(|view| Ok((lends(view)?, settings(view)?.group_builds)))?;
    if app.group.peers.lock().get(id).and_then(|peer| peer.builds) == Some(lends) {
        return Ok(());
    }
    match ask::ask::<SettingChanged>(app, to, &Stand::of_builds(value)).await {
        Ok(_) => {}
        // One that is too old to know what this is has nothing to do with it either. A newer one in its place asks for
        // it by the [list](ask::Sync) it begins with.
        Err(Error::Refused(why)) => log!("group: {} on builds: {why}", to.card.name),
        Err(error) => return Err(error),
    }
    app.group.peers.lock().entry(id.clone()).or_default().builds = Some(lends);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_that_says_nothing_of_a_fleet_has_none() {
        let is_able = |there: &str| Said::of(&serde_json::from_str(there).unwrap()).able;
        assert!(is_able(r#"{"key":"groupBuilds","value":true,"able":true}"#));
        assert!(!is_able(r#"{"key":"groupBuilds","value":true}"#));
    }
}
