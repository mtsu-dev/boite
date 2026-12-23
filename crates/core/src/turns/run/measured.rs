//! How full the window of a conversation is, and what its agent has not measured yet.

use super::Run;
use crate::{error::Result, store::Tx};
use api::threads::{Breakdown, Context, Thread};

impl Run {
    /// How full the window is, as the agent says. One that says no window means the one it had.
    pub(super) fn measured(
        &mut self,
        tx: &mut Tx,
        tokens: u64,
        window: Option<u64>,
        breakdown: Option<Breakdown>,
    ) -> Result<()> {
        let known = self.context.take().unwrap_or_default();
        let window = window.or(known.window);
        // An agent may say the same size again without it. One that does not add up is of another count.
        let breakdown = breakdown
            .filter(|of| (of.input + of.cache + of.output).abs_diff(tokens) <= 1)
            .or(known.breakdown.filter(|_| known.tokens == tokens));
        self.context = Some(Context { tokens, window, at: tx.now, breakdown, ..Context::default() });
        // Every answer moves it a little. The row follows by steps that someone could see.
        let moved = tokens.abs_diff(self.context_shown) > window.unwrap_or(200_000) / 100;
        if moved { self.show_context(tx) } else { Ok(()) }
    }

    /// The conversation is shorter from here on. What is left of it is not known until the agent measures it.
    pub(super) fn shortened(&mut self, tx: &mut Tx, before: Option<u64>, after: Option<u64>) -> Result<()> {
        let known = self.context.take().unwrap_or_default();
        let (tokens, before) = (after.unwrap_or_default(), before.or(known.before).filter(|_| after.is_none()));
        let pending = after.is_none().then_some(true);
        self.context_shown = tokens;
        self.context =
            Some(Context { tokens, window: known.window, at: tx.now, pending, before, ..Context::default() });
        tx.edit(self.thread, |thread: &mut Thread| thread.context = self.context.clone()).map(drop)
    }

    pub(super) fn show_context(&mut self, tx: &mut Tx) -> Result<()> {
        if let Some(context) = self.context.clone().filter(|context| context.tokens != self.context_shown) {
            self.context_shown = context.tokens;
            tx.edit(self.thread, |thread: &mut Thread| thread.context = Some(context))?;
        }
        Ok(())
    }

    /// What the conversation has used, said while nothing tells how full it is.
    pub(super) fn billed(&mut self, tx: &mut Tx, sum: u64) -> Result<()> {
        let Some(context) = self.context.as_mut().filter(|context| context.pending.is_some()) else { return Ok(()) };
        context.billed = Some(sum);
        tx.edit(self.thread, |thread: &mut Thread| thread.context = self.context.clone()).map(drop)
    }
}
