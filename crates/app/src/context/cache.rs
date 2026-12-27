//! How long the provider of an agent still remembers a conversation.

use crate::{texts::Text, theme::Theme, words::Words};
use api::{
    Time,
    threads::{PromptCache, Thread, ThreadStatus},
};
use egui::{Color32, Context};

const WARM: Text = Text("Prompt cache warm, about {} left", "Cache de prompt chaud, encore environ {}");
const MAYBE: Text =
    Text("Prompt cache maybe still warm, {} at most", "Cache de prompt peut-être encore chaud, {} au plus");
const COLD: Text = Text("Prompt cache cold", "Cache de prompt froid");
const COLD_SHORT: Text = Text("cache cold", "cache froid");

/// Seconds left under which it is about to be forgotten.
const SOON: i64 = 300;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// For so many seconds.
    Warm(i64),
    /// The provider may keep it that long, and does not promise it.
    Maybe(i64),
    Cold,
    /// Another model or another account never had it.
    Switched,
}

#[derive(Clone, Copy)]
pub struct Cache<'a> {
    pub kept: &'a PromptCache,
    pub state: State,
}

impl<'a> Cache<'a> {
    /// Nothing while a turn runs: it may begin again with each request.
    pub fn of(thread: &'a Thread) -> Option<Self> {
        let rests = !matches!(thread.status, ThreadStatus::Running | ThreadStatus::Queued | ThreadStatus::Waiting);
        let kept = thread.prompt_cache.as_ref().filter(|_| rests)?;
        let same = kept.model == thread.model && kept.account_id == thread.account_id;
        Some(Self { kept, state: if same { state(kept, Time::now()) } else { State::Switched } })
    }

    /// Draws again once a minute less is left.
    pub fn wake(self, ctx: &Context) {
        if let State::Warm(left) | State::Maybe(left) = self.state {
            ctx.request_repaint_after_secs(((left - 1).rem_euclid(60) + 1) as f32);
        }
    }

    pub fn name(self, words: &Words) -> String {
        match self.state {
            State::Warm(left) => words.fill(WARM, span(left)),
            State::Maybe(left) => words.fill(MAYBE, span(left)),
            State::Cold | State::Switched => words.say(COLD).into(),
        }
    }

    pub fn short(self, words: &Words) -> String {
        match self.state {
            State::Warm(left) | State::Maybe(left) => span(left),
            State::Cold | State::Switched => words.say(COLD_SHORT).into(),
        }
    }

    pub const fn is_cold(self) -> bool {
        matches!(self.state, State::Cold | State::Switched)
    }

    pub const fn ink(self, theme: &Theme) -> Color32 {
        match self.state {
            State::Warm(left) if left > SOON => theme.success,
            State::Warm(_) | State::Maybe(_) => theme.foreground,
            State::Cold | State::Switched => theme.muted,
        }
    }
}

fn state(kept: &PromptCache, now: Time) -> State {
    let past = (now.0 - kept.at.0).max(0);
    let left = |seconds: u32| (i64::from(seconds) * 1000 - past + 999) / 1000;
    match (left(kept.ttl_seconds), kept.max_seconds.map(left)) {
        (left, _) if left > 0 => State::Warm(left),
        (_, Some(most)) if most > 0 => State::Maybe(most),
        _ => State::Cold,
    }
}

/// Minutes, the last of them whole, and past an hour whole hours.
pub fn span(seconds: i64) -> String {
    match (seconds.max(1) + 59) / 60 {
        minutes @ ..60 => format!("{minutes}\u{a0}min"),
        minutes => format!("{}\u{a0}h", (minutes + 30) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, threads::CacheSource};

    #[test]
    fn a_cache_is_warm_then_maybe_then_cold() {
        let kept = PromptCache {
            at: Time(0),
            ttl_seconds: 300,
            max_seconds: Some(3600),
            source: CacheSource::Documented,
            read_tokens: 0,
            model: None,
            account_id: AccountId::new(),
        };
        let at = |seconds: i64| state(&kept, Time(seconds * 1000));
        assert!(at(10) == State::Warm(290) && at(300) == State::Maybe(3300) && at(3600) == State::Cold);
        assert_eq!(
            [1, 60, 61, 3540, 3541, 86_400].map(span),
            ["1\u{a0}min", "1\u{a0}min", "2\u{a0}min", "59\u{a0}min", "1\u{a0}h", "24\u{a0}h"]
        );
    }
}
