//! All that can leave this machine about how Boite is used. Each word comes from a list that is written here: a name
//! that is not in it is told as `other`, so nothing that a person wrote ever goes out.

use crate::token;
use api::{
    Time,
    telemetry::Mode,
    turns::{Execution, Operation, Turn, Usage},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{env::consts, sync::LazyLock, time::Duration};

/// Something that is counted.
pub enum Fact<'a> {
    /// The first time that anything is, on this machine.
    First,
    Ping,
    /// How long the core took to start.
    Launched(Duration),
    /// How long it ran.
    Ended(Duration),
    Project,
    /// A conversation, and its agent.
    Thread(&'a str),
    /// The turn of a conversation that another one started.
    Child(&'a Execution),
    Turn(&'a Turn),
}

const AGENTS: &[&str] =
    &["claude", "codex", "opencode", "opencode-v2", "pi", "dsh", "grok", "antigravity", "muse", "hermes", "vibe"];
const EFFORTS: &[&str] =
    &["default", "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent", "ultrathink"];
const SPEEDS: &[&str] = &["default", "standard", "fast"];
const PERMISSIONS: &[&str] = &["default", "acceptEdits", "plan", "bypassPermissions", "yolo", "dontAsk"];

const WEEK: u128 = 7 * 86_400_000;

static SYSTEM: LazyLock<String> = LazyLock::new(|| system(host::machine::release()));

/// What is told of it, when it is counted in this mode.
pub fn event(fact: &Fact, mode: Mode, version: &str) -> Option<Value> {
    if mode == Mode::Off {
        return None;
    }
    let is_whole = mode == Mode::Enhanced;
    let (name, facts) = match fact {
        Fact::First => ("first_run", json!({})),
        Fact::Ping => ("ping", json!({})),
        Fact::Launched(took) => ("app_launched", json!({ "duration_ms": span(*took) })),
        Fact::Ended(ran) => ("session_ended", json!({ "duration_ms": span(*ran) })),
        Fact::Project => ("project_added", json!({})),
        Fact::Thread(agent) => ("thread_spawned", json!({ "provider": one_of(agent, AGENTS) })),
        Fact::Child(run) if is_whole => ("subagent_started", selection(run)),
        Fact::Child(_) => return None,
        Fact::Turn(turn) => ("turn_finished", ended(turn, is_whole)),
    };
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_.+-".contains(&byte);
    let version = Some(version).filter(|version| (1..=32).contains(&version.len()) && version.bytes().all(is_plain));
    let mut event = json!({
        "name": name,
        "uuid": Uuid::new(),
        "app_version": version.unwrap_or("other"),
        "os": consts::OS,
        "os_version": *SYSTEM,
        "arch": match consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            "x86" => "ia32",
            _ => "other",
        },
        "client_ts": Time::now().iso(),
    });
    with(&mut event, facts);
    Some(event)
}

fn with(event: &mut Value, more: Value) {
    if let (Value::Object(event), Value::Object(more)) = (event, more) {
        event.extend(more);
    }
}

fn span(time: Duration) -> u64 {
    time.as_millis().min(WEEK) as u64
}

fn one_of<'a>(word: &'a str, words: &[&str]) -> &'a str {
    if words.contains(&word) { word } else { "other" }
}

fn ended(turn: &Turn, is_whole: bool) -> Value {
    let run = &turn.execution;
    let mut facts = json!({
        "provider": one_of(&run.provider_id, AGENTS),
        "outcome": turn.status,
        "duration_ms": span(turn.finished_at.unwrap_or_else(Time::now) - turn.started_at.unwrap_or(turn.queued_at)),
    });
    if !is_whole {
        return facts;
    }
    with(&mut facts, selection(run));
    with(
        &mut facts,
        json!({
            "permission_mode": one_of(json!(run.permission_mode).as_str().unwrap_or_default(), PERMISSIONS),
            "operation": match run.operation {
                None => "prompt",
                Some(Operation::Compact) => "compact",
                Some(_) => "other",
            },
        }),
    );
    if let Some(started) = turn.started_at {
        facts["queue_ms"] = json!(span(started - turn.queued_at));
    }
    if let Some(usage) = &turn.usage {
        with(&mut facts, tokens(usage));
    }
    facts
}

/// What was chosen for a turn.
fn selection(run: &Execution) -> Value {
    json!({
        "provider": one_of(&run.provider_id, AGENTS),
        "model": model(run.model.as_deref()),
        "effort": one_of(run.effort.as_deref().unwrap_or("default"), EFFORTS),
        "speed": one_of(run.speed.as_deref().unwrap_or("default"), SPEEDS),
    })
}

fn tokens(usage: &Usage) -> Value {
    // An exact count could tell one turn from another.
    let about = |tokens: u64| (tokens.saturating_add(50) / 100 * 100).min(10_000_000);
    json!({
        "input_tokens": about(usage.input_tokens),
        "output_tokens": about(usage.output_tokens),
        "cache_read_tokens": about(usage.cache_read_tokens),
        "cache_write_tokens": about(usage.cache_write_tokens),
    })
}

/// The public name of a model. What comes before a slash is where the person has it from.
fn model(chosen: Option<&str>) -> String {
    let chosen = chosen.unwrap_or("default").to_lowercase();
    let name = chosen.rsplit('/').next().unwrap_or_default();
    if matches!(&*chosen, "" | "default") {
        return "default".into();
    }
    let name = name.strip_suffix("[1m]").unwrap_or(name);
    let name = match name.rsplit_once('-') {
        Some((name, day)) if day.len() == 8 && is_number(day) => name,
        _ => name,
    };
    // Some agents have the effort in the name, and it is told next to it.
    let name = match name.rsplit_once('-') {
        Some((name, "minimal" | "low" | "medium" | "high" | "thinking")) => name,
        _ => name,
    };
    if name.len() <= 40 && is_public(name) { name.into() } else { "other".into() }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Families and not a list, so that a new model of one is counted by a Boite that is older. The relay has the same.
fn is_public(name: &str) -> bool {
    let is_version =
        |text: &str| text.split_once('.').map_or(is_number(text), |(big, small)| is_number(big) && is_number(small));
    let are_numbers = |all: &[&str]| (1..=2).contains(&all.len()) && all.iter().all(|one| is_number(one));
    let are = |all: &[&str], words: &[&str]| all.iter().all(|one| words.contains(one));
    let is_o = |text: &str| text.strip_prefix('o').is_some_and(|digit| digit.len() == 1 && is_number(digit));
    let parts: Vec<_> = name.split('-').collect();
    match &parts[..] {
        ["claude", "opus" | "sonnet" | "haiku" | "fable", version @ ..]
        | ["claude", version @ .., "opus" | "sonnet" | "haiku"] => are_numbers(version),
        ["opus" | "sonnet" | "haiku" | "fable" | "opusplan"] | ["deepseek", "chat" | "reasoner"] => true,
        ["gpt", version, more @ ..] => {
            let words =
                ["mini", "nano", "pro", "codex", "max", "spark", "sol", "terra", "luna", "astra", "chat", "latest"];
            is_version(version) && are(more, &words)
        }
        [name] | [name, "mini" | "pro"] if is_o(name) => true,
        ["gemini", version, "flash", "lite", more @ ..] | ["gemini", version, "pro" | "flash", more @ ..] => {
            is_version(version) && matches!(more, [] | ["preview"])
        }
        ["grok", "code", "fast", version] => is_number(version),
        ["grok", version, more @ ..] => {
            is_version(version) && are(more, &["fast", "mini", "heavy", "code", "reasoning"])
        }
        ["deepseek", version] => version.strip_prefix('v').is_some_and(is_version),
        ["glm", version] => is_version(version),
        ["kimi", version] => version.strip_prefix('k').is_some_and(is_version),
        _ => false,
    }
}

/// What a system calls itself, as long as it is no more than a name and a number.
fn system(release: Option<String>) -> String {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_ .+()-".contains(&byte);
    let is_name = |name: &String| {
        name.len() <= 48 && name.starts_with(|first: char| first.is_ascii_alphabetic()) && name.bytes().all(is_plain)
    };
    release.filter(is_name).unwrap_or_else(|| "other".into())
}

/// Random, and of the form that the relay takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Uuid(String);

impl Uuid {
    pub fn new() -> Self {
        let text = token::hash(token::new());
        // A 4, and one of 8, 9, a and b, say that it is random.
        let kind = ["8", "9", "a", "b"][usize::from(text.as_bytes()[16] % 4)];
        let [a, b, c, d, e] = [&text[..8], &text[8..12], &text[13..16], &text[17..20], &text[20..32]];
        Self(format!("{a}-{b}-4{c}-{kind}{d}-{e}"))
    }
}

impl TryFrom<String> for Uuid {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let parts: Vec<_> = text.split('-').collect();
        let is_one = matches!(parts[..], [a, b, c, d, e]
            if [a, b, c, d, e].map(str::len) == [8, 4, 4, 4, 12]
                && c.starts_with('4')
                && d.starts_with(['8', '9', 'a', 'b', 'A', 'B'])
                && [a, b, c, d, e].concat().bytes().all(|byte| byte.is_ascii_hexdigit()));
        if is_one { Ok(Self(text)) } else { Err("not a random UUID") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_public_model_is_named() {
        let public = [
            ("claude/claude-opus-4-8[1m]", "claude-opus-4-8"),
            ("claude-sonnet-5-20260612", "claude-sonnet-5"),
            ("claude-3-5-haiku", "claude-3-5-haiku"),
            ("opusplan", "opusplan"),
            ("codex/gpt-6.3-astra", "gpt-6.3-astra"),
            ("gpt-5.1-codex-max", "gpt-5.1-codex-max"),
            ("o3-mini", "o3-mini"),
            ("antigravity/gemini-3.8-flash-high", "gemini-3.8-flash"),
            ("gemini-3-flash-lite-preview", "gemini-3-flash-lite-preview"),
            ("claude-opus-4-6-thinking", "claude-opus-4-6"),
            ("opencode/zen/grok-code-fast-1", "grok-code-fast-1"),
            ("grok-4.5-fast", "grok-4.5-fast"),
            ("deepseek-v3.2", "deepseek-v3.2"),
            ("glm-4.6", "glm-4.6"),
            ("kimi-k2.5", "kimi-k2.5"),
        ];
        for (chosen, told) in public {
            assert_eq!(model(Some(chosen)), told, "{chosen}");
        }
        for chosen in [None, Some(""), Some("default")] {
            assert_eq!(model(chosen), "default");
        }
        for private in [
            "ft:gpt-5:me::1",
            "gpt-5-mine",
            "claude-opus-mine",
            "claude-opus-4-8-1",
            "o33",
            "my/house-model",
            "/home/me/model.gguf",
            "gemini-3-pro-lite",
            "deepseek-vv3",
            "opus-",
            "a/",
        ] {
            assert_eq!(model(Some(private)), "other", "{private}");
        }
    }

    #[test]
    fn a_system_is_a_name_and_a_number() {
        for (release, told) in [
            ("Windows 11 Pro 26200", "Windows 11 Pro 26200"),
            ("ubuntu 24.04", "ubuntu 24.04"),
            ("/home/me", "other"),
            ("10.0.0.1", "other"),
            ("", "other"),
        ] {
            assert_eq!(system(Some(release.into())), told);
        }
        assert_eq!(system(Some("a".repeat(49))), "other");
        assert_eq!(system(None), "other");
    }

    #[test]
    fn an_id_is_a_random_uuid() {
        let id = Uuid::new().0;
        assert_eq!(Uuid::try_from(id.clone()).map(|id| id.0), Ok(id));
        for wrong in ["", "00000000-0000-1000-8000-000000000000", "0000000g-0000-4000-8000-000000000000", "a-b-4-8-c"] {
            assert!(Uuid::try_from(wrong.to_string()).is_err(), "{wrong}");
        }
    }
}
