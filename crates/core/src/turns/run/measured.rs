//! How full the window of a conversation is, and what its agent has not measured yet.

use super::Run;
use crate::{
    error::Result,
    store::Tx,
    turns::{forget_session, left},
};
use agents::MOST;
use api::{
    messages::{Part, Trigger},
    threads::{Breakdown, Context, Thread},
};

impl Run {
    /// How full the window is, as the agent says: nothing when no window is that large. One that says no window means
    /// the one it had.
    pub(super) fn measured(
        &mut self,
        tx: &mut Tx,
        tokens: u64,
        window: Option<u64>,
        breakdown: Option<Breakdown>,
    ) -> Result<()> {
        if tokens > MOST {
            return Ok(());
        }
        let known = self.context.take().unwrap_or_default();
        let window = window.or(known.window);
        let is_news = known.pending.is_some() || window != known.window;
        // An agent may say the same size again without it. One that does not add up is of another count.
        let breakdown = breakdown
            .filter(|of| (of.input + of.cache + of.output).abs_diff(tokens) <= 1)
            .or(known.breakdown.filter(|_| known.tokens == tokens));
        let context = Context { tokens, window, at: tx.now, breakdown, ..Context::default() };
        self.context = Some(context.clone());
        if is_news {
            // Nobody knew how full it was, or of how much.
            self.context_shown = tokens;
            return self.hold(tx, context);
        }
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
        let context = Context { tokens, window: known.window, at: tx.now, pending, before, ..Context::default() };
        self.context = Some(context.clone());
        self.hold(tx, context)
    }

    /// The agent summed up the conversation in words: the next one begins with them, and with nothing of this session.
    pub(super) fn summed(&mut self, tx: &mut Tx, summary: String) -> Result<()> {
        let (trigger, summary) = (Trigger::Manual, Some(summary));
        let part = Part::Compaction { trigger, pre_tokens: None, post_tokens: None, summary, background: None };
        self.part(tx, part)?;
        if tx.get::<Thread>(self.thread)?.session_generation == self.generation {
            let context = self.context.clone();
            tx.edit(self.thread, |thread: &mut Thread| {
                forget_session(thread);
                thread.context = context;
            })?;
            // The session of another account would be told the summary of what it still has whole.
            left::shortened(tx, self.thread, self.generation + 1, None)?;
        }
        Ok(())
    }

    /// What the conversation has used, said while nothing tells how full it is.
    pub(super) fn billed(&mut self, tx: &mut Tx, sum: u64) -> Result<()> {
        let Some(context) = self.context.as_mut().filter(|context| context.pending.is_some()) else { return Ok(()) };
        context.billed = Some(sum);
        let context = context.clone();
        self.hold(tx, context)
    }
}
