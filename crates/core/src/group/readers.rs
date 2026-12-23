//! The machines whose agents may read what is said in the conversations of this one.
//!
//! To be in the group is not enough: the owner allows it, machine by machine. That holds for as long as neither of the
//! two leaves, so a machine that comes back is asked about anew.

use super::{member, required};
use crate::{
    App,
    error::Result,
    store::{Db, Tx},
};
use serde::Deserialize;
use std::collections::BTreeMap;

const DOCUMENT: &str = "group.readers";

/// The group, and which stay in it this is for each of the two.
type Stay = (String, u64, u64);

/// Lets them read, or no longer. Says nothing if the owner did not.
pub fn allow(tx: &mut Tx, id: &str, may: Option<bool>) -> Result<()> {
    let mut readers: BTreeMap<String, Stay> = tx.document(DOCUMENT)?;
    match may {
        Some(true) => drop(readers.insert(id.into(), stay(tx, tx.app, id)?)),
        Some(false) => drop(readers.remove(id)),
        None => return Ok(()),
    }
    tx.put_document(DOCUMENT, &readers)
}

/// One that the owner allowed there.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Granted {
    group_id: String,
    epoch: u64,
    self_epoch: u64,
}

/// Goes on with those of the Boite that this core takes the place of.
pub fn take_over(tx: &mut Tx, granted: BTreeMap<String, Granted>) -> Result<()> {
    let readers = granted.into_iter().map(|(id, granted)| (id, (granted.group_id, granted.epoch, granted.self_epoch)));
    tx.put_document(DOCUMENT, &readers.collect::<BTreeMap<String, Stay>>())
}

fn stay(db: &Db, app: &App, id: &str) -> Result<Stay> {
    Ok((required(db)?.id, member(db, id)?.epoch, member(db, &app.keys.id)?.epoch))
}

/// What a machine of the group said holds for as long as this is the same.
pub fn admission(db: &Db, app: &App, id: &str) -> Result<String> {
    let (group, theirs, own) = stay(db, app, id)?;
    Ok(serde_json::to_string(&(group, own, theirs))?)
}

/// Whether the agents of a machine of the group read the conversations of this one.
pub fn may_read(db: &Db, app: &App, id: &str) -> Result<bool> {
    let readers: BTreeMap<String, Stay> = db.document(DOCUMENT)?;
    Ok(readers.contains_key(id) && readers.get(id) == Some(&stay(db, app, id)?))
}
