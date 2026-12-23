//! How long a provider keeps the beginning of a conversation in its prompt cache, for the agents that do not say it.
//!
//! `docs/internals/prompt-cache.md` has the sources. A provider that publishes nothing has nothing here, and no clock is
//! shown for it.

use crate::Cached;

/// What Anthropic keeps when a request does not say for how long.
pub const ANTHROPIC: Cached = documented(300, None);

const fn documented(seconds: u32, most: Option<u32>) -> Cached {
    Cached { seconds, most, reported: false }
}

/// What OpenAI keeps for a request that asks for nothing else: 30 minutes after the last use from GPT-5.6 on, and up to
/// a day before.
pub fn openai(model: &str) -> Option<Cached> {
    let name = model.rsplit('/').next()?.to_ascii_lowercase();
    let version = name.strip_prefix("gpt-")?;
    let mut numbers = version.split(|letter: char| !letter.is_ascii_digit()).map(str::parse::<u32>);
    let major = numbers.next()?.ok()?;
    let minor = version.split_once('.').and_then(|_| numbers.next()?.ok()).unwrap_or(0);
    Some(documented(1800, ((major, minor) < (5, 6)).then_some(86_400)))
}

/// The same for OpenCode, whose models begin with the name of their provider.
pub fn opencode(model: &str) -> Option<Cached> {
    match model.split_once('/')?.0 {
        "anthropic" => Some(ANTHROPIC),
        "openai" => openai(model),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cache_lives_as_long_as_its_provider_publishes() {
        let long = |model: &str| openai(model).map(|cached| (cached.seconds, cached.most));
        assert_eq!(long("gpt-5.6"), Some((1800, None)));
        assert_eq!(long("openai/gpt-6-codex"), Some((1800, None)));
        assert_eq!(long("gpt-5.4-mini"), Some((1800, Some(86_400))));
        assert_eq!(long("gpt-5-2025"), Some((1800, Some(86_400))));
        assert_eq!(long("o4-mini"), None);
        assert_eq!(opencode("anthropic/claude-sonnet-5"), Some(ANTHROPIC));
        assert_eq!(opencode("openai/gpt-5.6"), openai("gpt-5.6"));
        assert_eq!(opencode("google/gemini-3"), None);
    }
}
