//! What the Operator of the Boite before this one had to do yet: its cards stay open, and what it did is not done again.

use super::cards::{self, Cards};
use crate::{
    contacts::{
        machines::{self, Withdrawn},
        requests,
    },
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
    // That Boite forgot what a yes had begun when it stopped, and brought plans here that nobody said yes to. Without a
    // card, a plan is one that [starts](cards::resume): these do not.
    let mut kept = requests::all(tx)?;
    for one in &mut kept {
        let has_card = former.cards.values().any(|card| card.request() == Some(&one.shown.id));
        one.shown.plan = one.shown.plan.take().filter(|_| has_card);
    }
    tx.put_document(requests::DOCUMENT, &kept)?;
    cards::keep(tx, &former.cards)?;
    for seq in former.waiting {
        tx.execute("INSERT INTO contact_chat_wakes SELECT seq FROM contact_messages WHERE seq = ?1", [seq])?;
    }
    let sql = "INSERT INTO contact_chat_work SELECT seq, ?2, ?3, ?4, ?5 FROM contact_messages WHERE seq = ?1";
    for Done(seq, outcome, project, brief, thread) in former.work {
        tx.execute(sql, (seq, outcome, project, brief, thread))?;
    }
    machines::take_over(tx, former.away, former.coming, &former.withdrawn)
}
