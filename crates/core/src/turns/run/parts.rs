//! What comes in an answer beside words and calls: notices, summaries, and what a person is asked.

use super::Run;
use crate::{asks, error::Result, guide, mochis, store::Tx, team, threads, turns::copies};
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
        let measured = self.context.as_ref().filter(|context| context.pending.is_none()).map(|context| context.tokens);
        let is_compaction = matches!(part, Part::Compaction { .. });
        if let Part::Compaction { trigger, pre_tokens, post_tokens, .. } = &mut part {
            // An agent takes one that the core asks for as asked by a person.
            if turn.is_some_and(|turn| turn.execution.automatic == Some(true)) {
                *trigger = Trigger::Auto;
            }
            *pre_tokens = pre_tokens.or(measured);
            self.shortened(tx, *pre_tokens, *post_tokens)?;
            copies::forget(tx, self.thread, "it was compacted otherwise");
            mochis::compacted(tx, self.thread)?;
            guide::compacted(tx, self.thread)?;
        }
        self.put(tx, place, &part)?;
        match self.turn.filter(|_| is_compaction) {
            Some(turn) => team::summed_up(tx, self.thread, turn),
            None => Ok(()),
        }
    }

    pub(super) fn ask(&mut self, tx: &mut Tx, turn: TurnId, ask: Ask) -> Result<()> {
        let place = self.next(tx)?;
        let part = asks::open(tx, self.thread, turn, place, ask)?;
        self.put(tx, place, &part)?;
        threads::count_asks(tx, self.thread)
    }
}
