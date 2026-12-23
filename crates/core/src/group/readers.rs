//! The machines whose agents may read what is said in the conversations of this one.
//!
//! To be in the group is not enough: the owner allows it, machine by machine. That holds for as long as neither of the
//! two leaves, so a machine that comes back is asked about anew.

use super::{
    Card,
    ask::{Directory, ask},
    card, member, others, required,
};
use crate::{
    App,
    error::Result,
    router::Routes,
    settings::settings,
    store::{Db, Tx},
};
use api::{
    DONE, Empty,
    group::MachineParams,
    talk::{Check, Identity, Peer, Peers, Trust, TrustParams, Untrust},
};
use std::collections::BTreeMap;

const DOCUMENT: &str = "group.readers";

/// The group, and which stay in it this is for each of the two.
type Stay = (String, u64, u64);

pub fn routes(routes: &mut Routes) {
    // The address of a link made by hand: a machine takes none in clear text but of its own loopback.
    routes.read::<Identity>(|view, _| {
        let url = settings(view)?.public_url.map_or_else(|| view.app.url.clone(), |own| own.0);
        Ok(Peer { url, ..peer(card(view, view.app)?, None) })
    });
    routes.read::<Peers>(|view, _| {
        let others = others(view, view.app)?.into_iter();
        others
            .map(|other| may_read(view, view.app, &other.card.core_id).map(|may| peer(other.card, Some(may))))
            .collect()
    });
    routes.write::<Trust>(|tx, TrustParams { peer }| trust(tx, peer));
    routes.write::<Untrust>(|tx, MachineParams { core_id }| {
        let mut readers: BTreeMap<String, Stay> = tx.document(DOCUMENT)?;
        readers.remove(&core_id);
        tx.put_document(DOCUMENT, &readers)?;
        Ok(DONE)
    });
    routes.call::<Check, _>(|ctx, MachineParams { core_id }| async move {
        let other = ctx.app.read(|view| member(view, &core_id))?;
        ask::<Directory>(ctx.app, &other, &Empty {}).await?;
        Ok(DONE)
    });
}

fn peer(card: Card, read_threads: Option<bool>) -> Peer {
    let url = card.addresses.0.into_iter().next().map(|address| address.0).unwrap_or_default();
    Peer { core_id: card.core_id, name: card.name, url, public_key: card.public_key, read_threads }
}

fn trust(tx: &mut Tx, asked: Peer) -> Result<Peer> {
    let other = member(tx, &asked.core_id)?;
    let mut readers: BTreeMap<String, Stay> = tx.document(DOCUMENT)?;
    match asked.read_threads {
        Some(true) => drop(readers.insert(asked.core_id.clone(), stay(tx, tx.app, &asked.core_id)?)),
        Some(false) => drop(readers.remove(&asked.core_id)),
        None => {}
    }
    tx.put_document(DOCUMENT, &readers)?;
    Ok(peer(other.card, Some(may_read(tx, tx.app, &asked.core_id)?)))
}

fn stay(db: &Db, app: &App, id: &str) -> Result<Stay> {
    Ok((required(db)?.id, member(db, id)?.epoch, member(db, &app.keys.id)?.epoch))
}

/// Whether the agents of a machine of the group read the conversations of this one.
pub fn may_read(db: &Db, app: &App, id: &str) -> Result<bool> {
    let readers: BTreeMap<String, Stay> = db.document(DOCUMENT)?;
    Ok(readers.get(id) == Some(&stay(db, app, id)?))
}
