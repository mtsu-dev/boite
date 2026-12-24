//! What the Operator of the Boite before this one had to do yet: its cards stay open, and what it did is not done again.

use super::cards::{self, Cards};
use crate::{
    contacts::machines::{self, Withdrawn},
    error::Result,
    store::Tx,
};
use serde::Deserialize;

pub struct Former {
    pub cards: Cards,
    /// The messages that ask for it and that it was not told of, by their numbers.
    pub waiting: Vec<i64>,
    pub work: Vec<Done>,
    /// The machine that runs it for the group, and the one that it is coming from.
    pub away: Option<String>,
    pub coming: Option<String>,
    pub withdrawn: Vec<Withdrawn>,
}

/// What became of work that a message asked for: a row of theirs.
#[derive(Deserialize)]
pub struct Done(i64, String, Option<String>, Option<String>, Option<String>);

/// Once the messages are here. What is of one that did not come stays there with it.
pub fn take_over(tx: &mut Tx, former: Former) -> Result<()> {
    cards::keep(tx, &former.cards)?;
    for seq in former.waiting {
        tx.execute("INSERT INTO contact_chat_wakes SELECT seq FROM contact_messages WHERE seq = ?1", [seq])?;
    }
    did(tx, &former.work, Some)?;
    machines::take_over(tx, former.away, former.coming, &former.withdrawn)
}

/// The same work is not started twice. `here` says which number a message of there has.
pub fn did(tx: &mut Tx, work: &[Done], here: impl Fn(i64) -> Option<i64>) -> Result<()> {
    let sql = "INSERT OR IGNORE INTO contact_chat_work
        SELECT seq, ?2, ?3, ?4, ?5 FROM contact_messages WHERE seq = ?1";
    for Done(seq, outcome, project, brief, thread) in work {
        if let Some(seq) = here(*seq) {
            tx.execute(sql, (seq, outcome, project, brief, thread))?;
        }
    }
    Ok(())
}
