use super::*;
use crate::Cached;

#[test]
fn it_says_how_long_the_provider_keeps_the_conversation() {
    let mut talk = Talk::running(&session());
    let mut kept = |api: &str, provider: &str, usage: Value| {
        let message = json!({
            "role": "assistant", "stopReason": "stop", "api": api, "provider": provider, "model": "gpt-5.4",
            "usage": usage,
        });
        let (events, _) = talk.hear(json!({ "type": "message_end", "message": message }));
        events.into_iter().find_map(|event| if let Event::Cached(life) = event { Some(life) } else { None })
    };
    let life = |seconds, most, reported| Some(Some(Cached { seconds, most, reported }));
    let claude = |usage| ("anthropic-messages", "anthropic", usage);
    let cases = [
        (claude(json!({ "cacheWrite": 4, "cacheWrite1h": 4 })), life(3600, None, true)),
        (claude(json!({ "cacheWrite": 4, "cacheWrite1h": 0 })), life(300, None, true)),
        (claude(json!({ "cacheWrite": 4 })), life(300, None, false)),
        // It is only read, and kept for as long again.
        (claude(json!({ "cacheRead": 4 })), Some(None)),
        (claude(json!({ "input": 4 })), None),
        (("openai-responses", "openai", json!({ "input": 4 })), life(1800, Some(86_400), false)),
        (("openai-codex-responses", "openai-codex", json!({ "input": 4 })), life(1800, Some(86_400), false)),
        // Another one that speaks as they do publishes nothing.
        (("openai-responses", "elsewhere", json!({ "input": 4 })), None),
        (("anthropic-messages", "elsewhere", json!({ "cacheWrite": 4 })), None),
    ];
    for ((api, provider, usage), expected) in cases {
        assert_eq!(kept(api, provider, usage.clone()), expected, "{api} {provider} {usage}");
    }
}
