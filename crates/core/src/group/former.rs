//! The group of the Boite that this core takes the place of.

use super::{Roster, SEEN, keep, merge::merge, roster};
use crate::{
    error::{Result, log},
    store::Tx,
};
use api::Time;
use std::collections::BTreeMap;

/// Goes on in it as this machine.
pub fn take_over(tx: &mut Tx, list: &Roster, seen: &BTreeMap<String, Time>) -> Result<()> {
    list.check()?;
    match list.member(&tx.app.keys.id) {
        Some(_) if roster(tx)?.is_none() => {
            keep(tx, Some(list))?;
            tx.put_document(SEEN, seen)
        }
        _ => Ok(()),
    }
}

/// Somebody changed it there since the last look: they left it, or are in another one. In the same one, both lists count.
/// `list` is none for a group that this machine left.
pub fn follow(tx: &mut Tx, list: Option<Roster>, seen: &BTreeMap<String, Time>) -> Result<()> {
    let (id, here) = (tx.app.keys.id.clone(), roster(tx)?);
    let Some(list) = list.filter(|list| list.member(&id).is_some()) else {
        return if here.is_some() { keep(tx, None) } else { Ok(()) };
    };
    let is_same = here.as_ref().is_some_and(|here| here.id == list.id);
    let next = match &here {
        Some(here) if is_same => merge(here, &list),
        _ => list,
    };
    if let Err(error) = next.check() {
        // The core has to start.
        log!("import: the group stays there: {}", error.problem().message);
        return Ok(());
    }
    if next.member(&id).is_none() {
        return keep(tx, None);
    }
    keep(tx, Some(&next))?;
    if is_same { Ok(()) } else { tx.put_document(SEEN, seen) }
}
