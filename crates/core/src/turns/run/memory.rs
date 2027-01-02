//! How long the provider of an agent keeps its conversation ready.

use super::Run;
use crate::{error::Result, store::Tx, turns::left};
use agents::Cached;
use api::{
    Time,
    threads::{CacheSource, Context, PromptCache, Thread},
    turns::Turn,
};

impl Run {
    pub(super) fn show_context(&mut self, tx: &mut Tx) -> Result<()> {
        if let Some(context) = self.context.clone().filter(|context| context.tokens != self.context_shown) {
            self.context_shown = context.tokens;
            self.hold(tx, context)?;
        }
        Ok(())
    }

    /// This is how full its conversation is, or the session that its conversation left.
    pub(super) fn hold(&self, tx: &mut Tx, mut context: Context) -> Result<()> {
        let thread = tx.get::<Thread>(self.thread)?;
        if thread.session_generation != self.generation {
            return left::holds(tx, self.thread, self.generation, context);
        }
        if self.model(tx)?.is_some_and(|model| model != thread.model) {
            // Its person has chosen another one since, which has a window of its own.
            context.window = None;
        }
        tx.edit(self.thread, |thread: &mut Thread| thread.context = Some(context)).map(drop)
    }

    /// The model that its turn was asked for.
    fn model(&self, tx: &Tx) -> Result<Option<Option<String>>> {
        self.turn.map(|turn| Ok(tx.get::<Turn>(turn)?.execution.model)).transpose()
    }

    /// Its provider read or wrote its cache. One that was only read is kept for as long as was said when it was written.
    pub(super) fn caches(&mut self, at: Time, life: Option<Cached>) -> Result<()> {
        let known = self.cached.take().and_then(|(_, known)| known);
        self.cached = Some((at, life.or(known)));
        Ok(())
    }

    /// How long the provider keeps the conversation from here, for whoever wonders whether to go on now or later.
    pub(super) fn keep_cache(&mut self, tx: &mut Tx) -> Result<()> {
        let Some((at, life)) = self.cached.take() else { return Ok(()) };
        let thread = tx.get::<Thread>(self.thread)?;
        if thread.session_generation != self.generation {
            return Ok(());
        }
        // It may be another one by now, which has read nothing yet.
        let model = self.model(tx)?.unwrap_or(thread.model);
        let known = thread.prompt_cache.filter(|it| it.model == model && it.account_id == thread.account_id);
        // Nobody knows what a turn without a count read: that is no zero.
        let read = self.usage.as_ref().map(|usage| usage.cache_read_tokens);
        let Some(read_tokens) = read.or(known.as_ref().map(|known| known.read_tokens)) else { return Ok(()) };
        let cache = match (life, known) {
            (Some(life), _) => PromptCache {
                at,
                ttl_seconds: life.seconds,
                max_seconds: life.most,
                source: if life.reported { CacheSource::Reported } else { CacheSource::Documented },
                read_tokens,
                model,
                account_id: thread.account_id,
            },
            // What was only read is kept for as long again as when it was written.
            (None, Some(known)) => PromptCache { at, read_tokens, ..known },
            (None, None) => return Ok(()),
        };
        tx.edit(self.thread, |thread: &mut Thread| thread.prompt_cache = Some(cache)).map(drop)
    }
}
