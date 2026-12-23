//! The projects that the [reviewer](super::shared) closed to a contact. Nothing opens one again by itself, neither a
//! [mochi](super::operator) nor what another machine of the group [says](super::copies): only the owner here does.

use super::{Known, changed, copies, find, follow::Way, reach, shared};
use crate::{
    error::Result,
    store::{Db, Tx},
};
use api::contacts::RevokeParams;
use std::collections::BTreeSet;

pub const DOCUMENT: &str = "contacts:barred";

/// Each a contact and a project of this machine.
pub type Barred = BTreeSet<(String, String)>;

pub fn is_barred(db: &Db, contact: &str, project: &str) -> Result<bool> {
    let barred: Barred = db.document(DOCUMENT)?;
    Ok(barred.iter().any(|one| one.0 == contact && one.1 == project))
}

/// Leaves out what of this machine is closed to it, whoever says that it is open.
pub fn less(db: &Db, mut known: Known) -> Result<Known> {
    let barred: Barred = db.document(DOCUMENT)?;
    let (id, grants) = (&known.shown.core_id, &mut known.shown.grants);
    grants.retain(|grant| !barred.iter().any(|one| one.0 == *id && one.1 == grant.project_id));
    Ok(known)
}

/// Closes one for good.
pub fn bar(tx: &mut Tx, contact: &str, project: &str) -> Result<()> {
    let mut barred: Barred = tx.document(DOCUMENT)?;
    barred.insert((contact.into(), project.into()));
    tx.put_document(DOCUMENT, &barred)?;
    if find(tx, contact)?.is_some() {
        let closed = RevokeParams { core_id: contact.into(), project_id: project.into(), machine: None };
        return reach::close(tx, closed).map(drop);
    }
    changed(tx);
    reach::leave(tx, contact, |one| one == project)?;
    reach::shut(tx, contact, copies::CLOSED)?;
    shared::settle(tx)
}

/// The owner here opens it again.
pub fn lift(tx: &mut Tx, contact: &str, project: &str) -> Result<()> {
    let mut barred: Barred = tx.document(DOCUMENT)?;
    if barred.remove(&(contact.into(), project.into())) { tx.put_document(DOCUMENT, &barred) } else { Ok(()) }
}

/// The contact is another machine of its owner from now on.
pub fn follow(tx: &mut Tx, way: &Way) -> Result<()> {
    let barred: Barred = tx.document(DOCUMENT)?;
    let named = |(contact, project)| (if contact == way.from { way.to.into() } else { contact }, project);
    tx.put_document(DOCUMENT, &barred.into_iter().map(named).collect::<Barred>())
}
