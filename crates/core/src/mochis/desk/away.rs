//! The places on desks of a conversation that was deleted, or left with its project, while it can still come back. They
//! go with the row of the conversation, so they wait in a document, which is erased with what was said there.

use super::{Place, places, put};
use crate::{
    error::Result,
    mochis::{Mochi, given},
    store::{Document, Tx},
};
use api::{MochiId, ThreadId};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct Away(Vec<(MochiId, Place)>);

impl Document for Away {
    const NAME: &'static str = "desk";
    type Id = ThreadId;
}

/// Before its row goes. What it was given to a mochi for is over.
pub fn put_away(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    given::put_away(tx, thread)?;
    let mut away = Away::default();
    let mochis = "SELECT mochi FROM desk WHERE thread = ?1 ORDER BY rowid";
    for mochi in tx.all(mochis, [thread], |row| row.get(0))? {
        let place = places(tx, mochi)?.into_iter().find(|place| place.thread == thread);
        away.0.extend(place.map(|place| (mochi, place)));
    }
    if away.0.is_empty() { Ok(()) } else { away.put(tx, thread) }
}

/// Once its row is back.
pub fn bring_back(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    for (mochi, place) in Away::of(tx, thread)?.0 {
        if tx.find::<Mochi>(mochi)?.is_some() {
            put(tx, mochi, &place)?;
        }
    }
    Away::forget(tx, thread)
}
