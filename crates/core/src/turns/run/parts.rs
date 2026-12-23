//! What comes in an answer beside words and calls: notices, summaries, and what a person is asked.

use super::Run;
use crate::{asks, error::Result, guide, mochis, snooze, store::Tx, threads};
use agents::Ask;
use api::{
    TurnId,
    messages::{Part, Trigger},
    turns::Turn,
};

impl Run {
    pub(super) fn part(&mut self, tx: &mut Tx, mut part: Part) -> Result<()> {
        let place = self.next(tx)?;
        let turn = self.turn.map_or(Ok(None), |turn| tx.find::<Turn>(turn))?;
        // An agent takes one that the core asks for as asked by a person.
        if let Part::Compaction { trigger, .. } = &mut part
            && turn.is_some_and(|turn| turn.execution.automatic == Some(true))
        {
            *trigger = Trigger::Auto;
        }
        self.put(tx, place, &part)?;
        if let Part::Compaction { .. } = part {
            mochis::compacted(tx, self.thread)?;
            guide::compacted(tx, self.thread)?;
        }
        Ok(())
    }

    pub(super) fn ask(&mut self, tx: &mut Tx, turn: TurnId, ask: Ask) -> Result<()> {
        let place = self.next(tx)?;
        let part = asks::open(tx, self.thread, turn, place, ask)?;
        self.put(tx, place, &part)?;
        threads::count_asks(tx, self.thread)?;
        snooze::end(tx, self.thread)
    }
}
