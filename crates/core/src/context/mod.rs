//! Presets of what a conversation starts with: a small worker needs its brief, and not all that the person set up.

mod ability;

pub use ability::leaves_all;

use crate::{
    error::{Result, refuse},
    providers::Provider,
};
use ability::{Ability, LIGHT, Reach, Tools};
use api::context::{Asked, ContextMode, Parts};

const PARTS: [&str; 4] = ["instructions", "guides", "mcp", "hooks"];
const FULL: &str = "full";
/// Its name, the [parts](PARTS) it keeps, and its tools.
type Preset = (&'static str, [bool; 4], Option<&'static [&'static str]>);
const PRESETS: [Preset; 3] =
    [(FULL, [true; 4], None), ("light", [false, false, false, true], Some(LIGHT)), ("neutral", [false; 4], None)];
const LONGEST_RULES: usize = 4000;
/// The name of what is no preset.
const CUSTOM: &str = "custom";

/// What a request comes to on an agent, or `None` for everything it has. A preset leaves out what this agent can go
/// without, and the answer says what really stayed. What somebody asks for by its name is done in full or refused.
pub fn resolve(provider: &Provider, asked: Option<Asked>) -> Result<Option<ContextMode>> {
    let Some(asked) = asked else { return Ok(None) };
    let (dropped, names_tools) = match &asked {
        Asked::Preset(_) => (vec![], false),
        Asked::Parts(parts) => (parts.drop.clone(), parts.tools.is_some()),
    };
    let Some(mut context) = read(asked)? else { return Ok(None) };
    fit(&provider.name, &Ability::of(provider), &mut context, &dropped, names_tools)?;
    Ok(Some(context).filter(|context| !is_everything(context)))
}

/// The same context on another agent, for a conversation that moves there.
pub fn on(provider: &Provider, context: Option<ContextMode>, from: &str) -> Result<Option<ContextMode>> {
    let Some(context) = context else { return Ok(None) };
    let rules = context.rules;
    if context.label != CUSTOM {
        let preset = Parts { preset: Some(context.label), rules, ..Parts::default() };
        return resolve(provider, Some(Asked::Parts(Box::new(preset))));
    }
    if context.tools.is_some() {
        refuse!(
            { "says": "context-tools", "from": from, "name": provider.name },
            "context.tools: the tools of this conversation are listed by the names of {from}. Start another one for {}.",
            provider.name
        );
    }
    let kept = [context.instructions, context.guides, context.mcp, context.hooks];
    let keep = PARTS.iter().zip(kept).filter(|(_, kept)| *kept).map(|(part, _)| part.to_string()).collect();
    let parts = Parts { preset: Some("neutral".into()), keep, rules, ..Parts::default() };
    resolve(provider, Some(Asked::Parts(Box::new(parts))))
}

/// Makes of a context what the agent called `name` can do of it.
fn fit(name: &str, ability: &Ability, context: &mut ContextMode, dropped: &[String], names_tools: bool) -> Result<()> {
    let parts = [
        ("instructions", ability.instructions, &mut context.instructions, "instruction files"),
        ("mcp", ability.mcp, &mut context.mcp, "MCP servers"),
        ("hooks", ability.hooks, &mut context.hooks, "hooks"),
    ];
    let can = parts.iter().filter(|(_, reach, ..)| *reach == Reach::All).map(|(part, ..)| *part);
    let can = ["guides"].into_iter().chain(can).collect::<Vec<_>>().join(", ");
    for (part, reach, kept, what) in parts {
        if *kept {
            continue;
        }
        let is_asked = dropped.iter().any(|dropped| dropped == part);
        match reach {
            Reach::All => {}
            Reach::Some(stays) if is_asked => refuse!("context.{part}: {name} keeps {stays}; on it, drop only {can}"),
            Reach::Some(_) => context.partly.push(part.into()),
            Reach::None if is_asked => {
                refuse!("context.{part}: {name} always starts with its own {what}; on it, drop only {can}")
            }
            Reach::None => *kept = true,
        }
    }
    match &ability.tools {
        Tools::Listed(light) if context.tools.is_some() && !names_tools => {
            context.tools = Some(light.iter().map(ToString::to_string).collect());
        }
        Tools::Named(names) => {
            let Some(tools) = &mut context.tools else { return Ok(()) };
            if !names_tools {
                *tools = names.light.iter().map(ToString::to_string).collect();
            } else if let Some(other) = tools.iter().find(|tool| !names.all.contains(&tool.as_str())) {
                let all = names.all.join(", ");
                refuse!("context.tools: {other} is not a {name} tool; expected some of {all}");
            } else if tools.iter().any(|tool| names.together.contains(&tool.as_str())) {
                let more = names.together.iter().filter(|tool| tools.iter().all(|kept| kept != *tool));
                let more: Vec<_> = more.map(ToString::to_string).collect();
                tools.extend(more);
            }
        }
        Tools::Optional | Tools::Fixed if names_tools => {
            refuse!("context.tools: {name} cannot start with only some of its tools")
        }
        Tools::Optional if context.tools.take().is_some() => context.partly.push("tools".into()),
        Tools::Fixed => context.tools = None,
        Tools::Listed(_) | Tools::Optional => {}
    }
    Ok(())
}

fn is_everything(context: &ContextMode) -> bool {
    let ContextMode { instructions, guides, mcp, hooks, tools, rules, partly, .. } = context;
    *instructions && *guides && *mcp && *hooks && tools.is_none() && rules.is_none() && partly.is_empty()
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
    let label = same.map_or(CUSTOM, |(name, ..)| name);
    if label == FULL && rules.is_none() {
        return Ok(None);
    }
    let label = if label == FULL { CUSTOM } else { label }.into();
    let [instructions, guides, mcp, hooks] = kept;
    Ok(Some(ContextMode { label, instructions, guides, mcp, hooks, tools, rules, partly: vec![] }))
}

fn is_tool(name: &str) -> bool {
    let known = |letter: char| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-';
    name.len() <= 64 && name.starts_with(|first: char| first.is_ascii_alphabetic()) && name.chars().all(known)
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
    use super::{
        ability::{Ability, Reach, Tools},
        fit, read,
    };
    use serde_json::{Value, from_value, json};

    #[test]
    fn a_context_says_what_the_agent_kept() {
        let some = || Ability {
            instructions: Reach::Some("its own file"),
            mcp: Reach::All,
            hooks: Reach::All,
            tools: Tools::Optional,
        };
        let none = || Ability { instructions: Reach::None, mcp: Reach::None, hooks: Reach::None, tools: Tools::Fixed };
        let of = |ability: Ability, asked: Value| {
            let (drops, tools) = (asked["drop"].clone(), !asked["tools"].is_null());
            let mut context = read(from_value(asked).unwrap()).unwrap().unwrap();
            let dropped: Vec<String> = from_value(drops).unwrap_or_default();
            match fit("Agent", &ability, &mut context, &dropped, tools) {
                Ok(()) => {
                    let kept = [context.instructions, context.guides, context.mcp, context.hooks].map(u8::from);
                    format!("{kept:?} {} partly {}", context.tools.is_some(), context.partly.join(" "))
                }
                Err(error) => error.problem().message,
            }
        };
        let light = json!({ "preset": "light" });
        assert_eq!(of(some(), light.clone()), "[0, 0, 0, 1] false partly instructions tools");
        assert_eq!(of(none(), light), "[1, 0, 1, 1] false partly ");
        for (ability, asked, expected) in [
            (
                some(),
                json!({ "drop": ["instructions"] }),
                "context.instructions: Agent keeps its own file; on it, drop only guides, mcp, hooks",
            ),
            (
                none(),
                json!({ "drop": ["mcp"] }),
                "context.mcp: Agent always starts with its own MCP servers; on it, drop only guides",
            ),
            (some(), json!({ "tools": ["Read"] }), "context.tools: Agent cannot start with only some of its tools"),
        ] {
            assert_eq!(of(ability, asked), expected);
        }
    }

    /// The agents of one protocol can do more or less, each by its own names.
    #[test]
    fn what_an_agent_leaves_out_is_its_own() {
        let of = |id: &str, asked: Value| {
            let name = match id {
                "grok" => "Grok",
                "antigravity" => "Antigravity",
                _ => "OpenCode",
            };
            let (drops, tools) = (asked["drop"].clone(), !asked["tools"].is_null());
            let mut context = read(from_value(asked).unwrap()).unwrap().unwrap();
            let dropped: Vec<String> = from_value(drops).unwrap_or_default();
            match fit(name, &Ability::acp(id, &[id.into()]), &mut context, &dropped, tools) {
                Ok(()) => {
                    let kept = [context.instructions, context.guides, context.mcp, context.hooks].map(u8::from);
                    let tools = context.tools.map_or("-".into(), |tools| tools.join(" "));
                    format!("{kept:?} {tools} partly {}", context.partly.join(" "))
                }
                Err(error) => error.problem().message,
            }
        };
        let light = || json!("light");
        for (id, asked, expected) in [
            ("opencode", light(), "[0, 0, 0, 1] bash read edit write apply_patch glob grep partly instructions"),
            ("opencode-v2", light(), "[0, 0, 0, 1] - partly instructions"),
            (
                "antigravity",
                light(),
                "[1, 0, 0, 1] run_command view_file create_file edit_file find_file search_directory list_directory \
                 partly mcp",
            ),
            ("antigravity", json!("neutral"), "[1, 0, 0, 1] - partly mcp"),
            ("grok", light(), "[1, 0, 1, 1] - partly "),
            (
                "opencode",
                json!({ "preset": "neutral", "tools": ["read", "write"] }),
                "[0, 0, 0, 0] read write edit apply_patch partly instructions",
            ),
            (
                "opencode",
                json!({ "drop": ["instructions"] }),
                "context.instructions: OpenCode keeps its AGENTS.md files and the instructions its config names; on it, \
                 drop only guides, mcp, hooks",
            ),
            (
                "opencode-v2",
                json!({ "tools": ["read"] }),
                "context.tools: OpenCode cannot start with only some of its tools",
            ),
            (
                "antigravity",
                json!({ "drop": ["mcp"] }),
                "context.mcp: Antigravity keeps the servers of its mcp_config.json; on it, drop only guides",
            ),
        ] {
            assert_eq!(of(id, asked.clone()), expected, "{id} {asked}");
        }
        let other = of("antigravity", json!({ "tools": ["view_file", "invoke_subagent"] }));
        assert!(other.starts_with("context.tools: invoke_subagent is not a Antigravity tool"), "{other}");
    }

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
