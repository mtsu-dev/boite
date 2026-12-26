//! The requests an agent makes of its model in a turn, and taking back what one of them answered.

use super::Run;
use crate::{error::Result, messages::Place, store::Tx};
use api::messages::{Part, Text};
use serde::{Deserialize, Serialize};

/// How many of them can still be taken back.
const KEPT: usize = 8;

#[derive(Serialize, Deserialize)]
pub struct Request {
    id: String,
    /// The first part of its answer, once it has one.
    from: Option<Place>,
}

impl Run {
    pub(super) fn asks_again(&mut self, tx: &mut Tx, id: String) -> Result<()> {
        self.settle(tx, false)?;
        self.requests.push(Request { id, from: None });
        let old = self.requests.len().saturating_sub(KEPT);
        self.requests.drain(..old);
        Ok(())
    }

    /// A part begins there.
    pub(super) fn begins_at(&mut self, place: Place) {
        if let Some(request) = self.requests.last_mut() {
            request.from.get_or_insert(place);
        }
    }

    /// Empties the parts of an answer. They keep their places, which the clients count.
    pub(super) fn take_back(&mut self, tx: &mut Tx, id: &str) -> Result<()> {
        self.settle(tx, false)?;
        let Some(at) = self.requests.iter().rposition(|request| request.id == id) else { return Ok(()) };
        let next = self.requests[at + 1..].iter().find_map(|request| request.from);
        let Some(from) = self.requests[at].from.take() else { return Ok(()) };
        let until = next.unwrap_or(Place { message: i64::MAX, index: 0 });
        self.drop_calls(&(from..until));
        // What others said meanwhile has a message of its own.
        let sql = "SELECT message, idx FROM parts JOIN messages ON messages.seq = message
            WHERE turn = ?1 AND (message, idx) >= (?2, ?3) AND (message, idx) < (?4, ?5)
              AND (message = ?2 OR data ->> 'state' = 'streaming')";
        let range = (self.turn, from.message, from.index as i64, until.message, until.index as i64);
        for (message, index) in tx.all(sql, range, |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))? {
            self.put(tx, Place { message, index: index as usize }, &Part::Text(Text::default()))?;
        }
        Ok(())
    }
}
