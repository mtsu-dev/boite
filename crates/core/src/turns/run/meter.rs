//! How full the window of an agent is, as its conversation shows it.

use super::Run;
use crate::{
    error::Result,
    store::Tx,
    turns::{forget_session, left},
};
use api::{
    TurnId,
    messages::{Part, Trigger},
    threads::{Context, Thread},
    turns::Turn,
};

impl Run {
    /// What the last request filled. One that names no window has that of the one before, on the same model.
    pub(super) fn measured(&mut self, tx: &mut Tx, tokens: u64, window: Option<u64>) -> Result<()> {
        let known = self.context.take().or(self.shown(tx)?);
        let waits = known.as_ref().is_some_and(|known| known.pending.is_some());
        let window = window.or_else(|| known.filter(|_| self.is_same_model(tx))?.window);
        self.context = Some(Context { tokens, window, at: tx.now, pending: None });
        self.measured_on.clone_from(&self.session.model);
        // Every answer moves it a little. The row follows by steps that someone could see.
        let moved = tokens.abs_diff(self.context_shown) > window.unwrap_or(200_000) / 100;
        if waits || moved && self.turn.is_some() { self.show_context(tx) } else { Ok(()) }
    }

    /// The agent summed up what was said: how much that is, it says with its next answer.
    pub(super) fn emptied(&mut self, tx: &mut Tx) -> Result<()> {
        let known = self.context.take().or(self.shown(tx)?);
        let window = known.filter(|_| self.is_same_model(tx)).and_then(|known| known.window);
        self.context = Some(Context { tokens: 0, window, at: tx.now, pending: Some(true) });
        self.show_context(tx)
    }

    /// The agent summed up the conversation in words: the next one begins with them, and with nothing of this session.
    pub(super) fn summed(&mut self, tx: &mut Tx, turn: TurnId, summary: String) -> Result<()> {
        let known = self.context.take().or(self.shown(tx)?);
        let is_automatic = tx.get::<Turn>(turn)?.execution.automatic == Some(true);
        let trigger = if is_automatic { Trigger::Auto } else { Trigger::Manual };
        let pre_tokens = known.as_ref().map(|known| known.tokens).filter(|tokens| *tokens > 0);
        self.part(tx, Part::Compaction { trigger, pre_tokens, post_tokens: None, summary: Some(summary) })?;
        let thread = tx.get::<Thread>(self.thread)?;
        if thread.session_generation != self.generation {
            return Ok(());
        }
        let window = known.and_then(|known| known.window);
        let (at, waits) = (tx.now, Some(true));
        tx.edit(self.thread, |thread: &mut Thread| {
            forget_session(thread);
            thread.context = Some(Context { tokens: 0, window, at, pending: waits });
        })?;
        Ok(())
    }

    fn shown(&self, tx: &Tx) -> Result<Option<Context>> {
        Ok(tx.get::<Thread>(self.thread)?.context)
    }

    /// Whether the window that is known is that of the model at work.
    fn is_same_model(&self, tx: &Tx) -> bool {
        if self.measured_on.is_some() || self.context_shown > 0 {
            return self.measured_on == self.session.model;
        }
        // Another process measured it. The turn says what changed since.
        let turn = self.turn.and_then(|turn| tx.get::<Turn>(turn).ok());
        turn.and_then(|turn| turn.switched).is_none_or(|switch| switch.from.model == switch.to.model)
    }

    pub(super) fn show_context(&mut self, tx: &mut Tx) -> Result<()> {
        let is_news = |context: &Context| context.pending.is_some() || context.tokens != self.context_shown;
        if let Some(context) = self.context.clone().filter(is_news) {
            self.context_shown = context.tokens;
            if tx.get::<Thread>(self.thread)?.session_generation != self.generation {
                return left::holds(tx, self.thread, self.generation, context);
            }
            if self.shown(tx)?.is_none_or(|shown| shown.pending != context.pending || shown.tokens != context.tokens) {
                tx.edit(self.thread, |thread: &mut Thread| thread.context = Some(context))?;
            }
        }
        Ok(())
    }
}
