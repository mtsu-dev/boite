//! Presets of what a conversation starts with: a small worker needs its brief, and not all that the person set up.

use crate::{
    error::{Result, refuse},
    providers::Provider,
};
use agents::Protocol;
use api::context::{Asked, ContextMode, Parts};

const PARTS: [&str; 4] = ["instructions", "guides", "mcp", "hooks"];
/// What `light` keeps. A name that a system lacks, as PowerShell on Linux, is ignored by the agent.
const LIGHT: &[&str] = &["Bash", "PowerShell", "Read", "Write", "Edit", "Glob", "Grep"];
const FULL: &str = "full";
/// Its name, the [parts](PARTS) it keeps, and its tools.
type Preset = (&'static str, [bool; 4], Option<&'static [&'static str]>);
const PRESETS: [Preset; 3] =
    [(FULL, [true; 4], None), ("light", [false, false, false, true], Some(LIGHT)), ("neutral", [false; 4], None)];
const LONGEST_RULES: usize = 4000;

/// What a request comes to on an agent, or `None` for everything it has.
pub fn resolve(provider: &Provider, asked: Option<Asked>) -> Result<Option<ContextMode>> {
    let context = asked.map(read).transpose()?.flatten();
    if let Some(context) = &context {
        check(provider, context)?;
    }
    Ok(context)
}

/// The same whatever the agent is.
pub fn read(asked: Asked) -> Result<Option<ContextMode>> {
    let asked = match asked {
        Asked::Preset(preset) => Parts { preset: Some(preset), ..Parts::default() },
        Asked::Parts(parts) => *parts,
    };
    let preset = asked.preset.as_deref().unwrap_or(FULL);
    let Some((_, mut kept, tools)) = PRESETS.into_iter().find(|(name, ..)| *name == preset) else {
        refuse!("context.preset: expected full, light, neutral");
    };
    if let Some(both) = asked.keep.iter().find(|part| asked.drop.contains(part)) {
        refuse!("context.keep: {both} is both kept and dropped");
    }
    for (field, named, keeps) in [("keep", &asked.keep, true), ("drop", &asked.drop, false)] {
        for part in named {
            match PARTS.iter().position(|known| known == part) {
                Some(at) => kept[at] = keeps,
                None => refuse!("context.{field}: expected a list of {}", PARTS.join(", ")),
            }
        }
    }
    let mut tools: Option<Vec<String>> = tools.map(|tools| tools.iter().map(ToString::to_string).collect());
    if let Some(named) = asked.tools {
        if named.is_empty() || !named.iter().all(|tool| is_tool(tool)) {
            refuse!("context.tools: expected a non-empty list of tool names such as Read, Grep, Bash");
        }
        tools = Some(named);
    }
    let rules = asked.rules.map(|rules| rules.trim().to_string());
    match rules.as_ref().map(|rules| rules.chars().count()) {
        Some(0) => refuse!("context.rules: expected some text"),
        Some(length) if length > LONGEST_RULES => {
            refuse!("context.rules: {length} characters; at most {LONGEST_RULES}")
        }
        _ => {}
    }
    let same = PRESETS.iter().find(|(_, parts, listed)| {
        *parts == kept
            && listed.is_some() == tools.is_some()
            && listed.is_none_or(|listed| tools.as_deref().is_some_and(|tools| tools == listed))
    });
    let label = same.map_or("custom", |(name, ..)| name);
    if label == FULL && rules.is_none() {
        return Ok(None);
    }
    let label = if label == FULL { "custom" } else { label }.into();
    let [instructions, guides, mcp, hooks] = kept;
    Ok(Some(ContextMode { label, instructions, guides, mcp, hooks, tools, rules }))
}

fn is_tool(name: &str) -> bool {
    let known = |letter: char| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-';
    name.len() <= 64 && name.starts_with(|first: char| first.is_ascii_alphabetic()) && name.chars().all(known)
}

/// Refuses what an agent cannot leave out. The guides and the rules are words of Boite, which every agent takes.
pub fn check(provider: &Provider, context: &ContextMode) -> Result<()> {
    match provider.protocol {
        Some(Protocol::Claude | Protocol::Echo) => return Ok(()),
        Some(Protocol::Acp | Protocol::Codex | Protocol::Muse) | None => {}
    }
    let ContextMode { instructions, mcp, hooks, tools, .. } = context;
    if tools.is_some() {
        refuse!("context.tools: {} cannot start with only some of its tools", provider.name);
    }
    let own =
        [("instructions", instructions, "instruction files"), ("mcp", mcp, "MCP servers"), ("hooks", hooks, "hooks")];
    match own.iter().find(|(_, kept, _)| !**kept) {
        Some((part, _, what)) => {
            refuse!("context.{part}: {} always starts with its own {what}; on it, drop only guides", provider.name)
        }
        None => Ok(()),
    }
}

/// What an agent is told: the rules of its conversation, then what Boite tells every one.
pub fn instructions(context: Option<&ContextMode>, guide: String) -> String {
    let Some(ContextMode { guides, rules, .. }) = context else { return guide };
    let rules = rules.as_ref().map(|rules| {
        format!(
            "Rules for this conversation, set by whoever started it. They take precedence over anything else you are \
             told:\n{rules}"
        )
    });
    rules.into_iter().chain(guides.then_some(guide)).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::read;
    use serde_json::{Value, from_value, json};

    #[test]
    fn a_request_is_a_preset_or_what_differs_from_one() {
        let of = |asked: Value| match read(from_value(asked).unwrap()) {
            Ok(context) => context.map_or_else(
                || "full".into(),
                |context| {
                    let kept = [context.instructions, context.guides, context.mcp, context.hooks].map(u8::from);
                    format!("{} {kept:?} {}", context.label, context.tools.map_or(0, |tools| tools.len()))
                },
            ),
            Err(error) => error.problem().message,
        };
        for (asked, expected) in [
            (json!({}), "full"),
            (json!({ "preset": "light" }), "light [0, 0, 0, 1] 7"),
            (json!({ "preset": "light", "drop": ["hooks"] }), "custom [0, 0, 0, 0] 7"),
            (json!({ "preset": "neutral", "keep": ["mcp"] }), "custom [0, 0, 1, 0] 0"),
            (json!({ "drop": ["instructions", "guides", "mcp", "hooks"] }), "neutral [0, 0, 0, 0] 0"),
            (json!({ "rules": "Be brief." }), "custom [1, 1, 1, 1] 0"),
            (json!({ "preset": "tiny" }), "context.preset: expected full, light, neutral"),
            (json!({ "keep": ["mcp"], "drop": ["mcp"] }), "context.keep: mcp is both kept and dropped"),
            (json!({ "drop": ["all"] }), "context.drop: expected a list of instructions, guides, mcp, hooks"),
            (json!({ "rules": " " }), "context.rules: expected some text"),
            (
                json!({ "tools": ["Read it"] }),
                "context.tools: expected a non-empty list of tool names such as Read, Grep, Bash",
            ),
        ] {
            assert_eq!(of(asked.clone()), expected, "{asked}");
        }
    }
}
