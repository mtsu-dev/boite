//! Which mochi has a conversation in hand.

use super::Mochi;
use crate::store::Store;
use api::{
    MochiId, ThreadId,
    mochis::{Get, Origin},
};
use std::collections::HashMap;

pub fn known(store: &Store, id: MochiId) -> Option<&Mochi> {
    store.mochis.iter().find(|mochi| mochi.id == id)
}

/// The one of each conversation of a machine: whose it is, else who was given it, else who started it. One that a mochi
/// only follows is not its own.
pub fn of_all(store: &Store) -> HashMap<ThreadId, MochiId> {
    let mut hands = HashMap::new();
    let Some(known) = store.facts.known::<Get>() else { return hands };
    let own = known.sessions.iter().map(|session| (session.thread_id, session.agent_id));
    let given = known.entrusted.iter().map(|given| (given.thread_id, given.agent_id));
    let begun = known
        .watches
        .iter()
        .filter(|watch| watch.core_id.is_none() && matches!(watch.origin, Origin::Started | Origin::Entrusted));
    for (thread, mochi) in own.chain(given).chain(begun.map(|watch| (watch.thread_id, watch.agent_id))) {
        hands.entry(thread).or_insert(mochi);
    }
    hands
}
