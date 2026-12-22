//! What the administrator of this machine decided for everyone on it, which no switch of a person overrides.
//!
//! Their file is read whenever a rule is asked for, so an edit counts at once. This core follows the rules about
//! agents, updates, previews and MCP servers. It names every other one as a rule it does not follow, for the
//! administrator to see. What makes no sense is as strict as it can be.

use crate::error::Error;
use api::{
    Time,
    policy::{Block, Fault, Policy, Rules, UpdateRule, UpdateRules},
};
use serde_json::{Map, Value, json};
use std::{
    env, fs,
    io::{ErrorKind, Read},
    path::PathBuf,
};

const NO_UPDATES: UpdateRules =
    UpdateRules { app: Some(UpdateRule::Off), server: Some(UpdateRule::Off), agents: Some(UpdateRule::Off) };
/// Far more than every rule takes.
const MOST: u64 = 256 << 10;

pub fn read() -> Policy {
    let usual = host::machine::policy();
    let file = match env::var_os("BOITE_POLICY_FILE") {
        // For servers and tests. One that may be there and cannot be looked at counts as there.
        Some(named) if !usual.try_exists().unwrap_or(true) => PathBuf::from(named),
        _ => usual,
    };
    let mut text = String::new();
    let read = fs::File::open(&file).and_then(|open| open.take(MOST).read_to_string(&mut text));
    let file = file.to_string_lossy().into_owned();
    match read {
        Ok(_) => parse(file, &text),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => empty(file),
        Err(error) => closed(file, &format!("cannot be read ({error})")),
    }
}

/// The rule that keeps an agent from running, if there is one.
pub fn block(policy: &Policy, id: &str) -> Option<Block> {
    let names = |list: &Vec<String>| list.iter().any(|name| *name == id.to_lowercase());
    let rules = &policy.values.providers;
    let rule = if rules.allow.as_ref().is_some_and(|allow| !names(allow)) {
        "providers.allow"
    } else if rules.deny.as_ref().is_some_and(names) {
        "providers.deny"
    } else {
        return None;
    };
    Some(Block { policy: rule.into(), file: policy.file.clone() })
}

/// Why `what` does not happen here.
pub fn refusal(what: &str, Block { policy, file }: Block) -> Error {
    let place = file.as_deref().unwrap_or("its policy file");
    let message = format!("{what} is blocked by your organization's policy, rule {policy} in {place}.");
    Error::Because(message, json!({ "disabled": true, "policy": policy, "file": file }))
}

fn empty(file: String) -> Policy {
    Policy {
        file: Some(file),
        present: false,
        values: Rules::default(),
        locked: vec![],
        problems: vec![],
        failed_closed: false,
        read_at: Time::now(),
    }
}

fn closed(file: String, why: &str) -> Policy {
    let message = format!("{file} {why}. Every rule is as strict as it can be until it is fixed.");
    let fault = Fault { file: file.clone(), field: "(file)".into(), expected: "a JSON object".into(), message };
    let mut policy = Policy { present: true, failed_closed: true, problems: vec![fault], ..empty(file) };
    policy.values.updates = NO_UPDATES;
    policy.values.providers.allow = Some(vec![]);
    policy.values.previews.remote_resources = Some(false);
    policy.values.mcp = Some(false);
    policy.values.mochi_remote_access = Some(false);
    lock(policy)
}

fn parse(file: String, text: &str) -> Policy {
    let all: Map<String, Value> = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(all) => all,
        Err(error) => return closed(file, &format!("is not a JSON object ({error})")),
    };
    let mut policy = Policy { present: true, ..empty(file.clone()) };
    for (name, value) in &all {
        let rules = match value {
            Value::Object(rules) => rules.iter().map(|(rule, value)| (format!("{name}.{rule}"), value)).collect(),
            _ => vec![(name.clone(), value)],
        };
        for (field, value) in rules {
            if let Err(expected) = follow(&mut policy.values, &field, value) {
                let value: String = value.to_string().chars().take(60).collect();
                let message = format!("{file}: the rule {field} is {value}. Boite expected {expected}.");
                policy.problems.push(Fault { file: file.clone(), field, expected: expected.into(), message });
            }
        }
    }
    lock(policy)
}

/// Takes one rule. Else says what it should have been, and is as strict as it could have been.
fn follow(rules: &mut Rules, field: &str, value: &Value) -> Result<(), &'static str> {
    let (agents, updates) = (&mut rules.providers, &mut rules.updates);
    let taken = match field {
        // Nothing may run when `deny` made no sense, whatever this one says.
        "providers.allow" => ids(value).map(|allow| agents.allow = Some(agents.allow.take().unwrap_or(allow))),
        "providers.deny" => ids(value).map(|deny| agents.deny = Some(deny)),
        "updates.app" => update(value).map(|rule| updates.app = Some(rule)),
        "updates.server" => update(value).map(|rule| updates.server = Some(rule)),
        "updates.agents" => update(value).map(|rule| updates.agents = Some(rule)),
        "previews.remoteResources" => value.as_bool().map(|rule| rules.previews.remote_resources = Some(rule)),
        "mcp" => value.as_bool().map(|rule| rules.mcp = Some(rule)),
        "mochiRemoteAccess" => value.as_bool().map(|rule| rules.mochi_remote_access = Some(rule)),
        _ => None,
    };
    match field {
        _ if taken.is_some() => Ok(()),
        "providers" | "providers.allow" | "providers.deny" => {
            agents.allow = Some(vec![]);
            Err("allow and deny, each a list of ids of agents")
        }
        "updates" | "updates.app" | "updates.server" | "updates.agents" => {
            *updates = NO_UPDATES;
            Err(r#"app, server and agents, each "off", "check" or "auto""#)
        }
        "previews" | "previews.remoteResources" => {
            rules.previews.remote_resources = Some(false);
            Err("remoteResources, which is true or false")
        }
        "mcp" => {
            rules.mcp = Some(false);
            Err("true or false")
        }
        "mochiRemoteAccess" => {
            rules.mochi_remote_access = Some(false);
            Err("true or false")
        }
        _ => Err(
            "one that this version of Boite follows: those of providers, updates and previews, mcp and mochiRemoteAccess",
        ),
    }
}

fn update(value: &Value) -> Option<UpdateRule> {
    serde_json::from_value(value.clone()).ok()
}

fn ids(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|id| Some(id.as_str()?.to_lowercase())).collect()
}

fn lock(mut policy: Policy) -> Policy {
    let Rules { updates, providers, previews, mcp, mochi_remote_access } = &policy.values;
    let rules = [
        ("updates.app", updates.app.is_some()),
        ("updates.server", updates.server.is_some()),
        ("updates.agents", updates.agents.is_some()),
        ("providers.allow", providers.allow.is_some()),
        ("providers.deny", providers.deny.is_some()),
        ("previews.remoteResources", previews.remote_resources.is_some()),
        ("mcp", mcp.is_some()),
        ("mochiRemoteAccess", mochi_remote_access.is_some()),
    ];
    policy.locked = rules.into_iter().filter(|(_, holds)| *holds).map(|(name, _)| name.into()).collect();
    policy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_that_makes_no_sense_is_strict() {
        // The file, whether `one` and `two` may run, how agents are updated, and how much is wrong.
        let cases = [
            ("{}", [true, true], None, 0),
            (
                r#"{"providers":{"allow":["One"]},"updates":{"agents":"check"}}"#,
                [true, false],
                Some(UpdateRule::Check),
                0,
            ),
            (r#"{"providers":{"deny":["one"]}}"#, [false, true], None, 0),
            (r#"{"providers":{"allow":["one","two"],"deny":["two"]}}"#, [true, false], None, 0),
            (r#"{"providers":{"allow":["one"],"deny":"two"}}"#, [false, false], None, 1),
            (r#"{"providers":{"deny":["one",2]}}"#, [false, false], None, 1),
            (r#"{"providers":["one"],"updates":"auto"}"#, [false, false], Some(UpdateRule::Off), 2),
            (r#"{"updates":{"agents":"never","app":"off"},"mcp":false}"#, [true, true], Some(UpdateRule::Off), 1),
            (r#"{"previews":{"remoteResources":true}}"#, [true, true], None, 0),
            (r#"{"previews":{"remoteResources":"no"}}"#, [true, true], None, 1),
            ("{\"providers\":", [false, false], Some(UpdateRule::Off), 1),
            ("[]", [false, false], Some(UpdateRule::Off), 1),
        ];
        for (text, run, updates, problems) in cases {
            let policy = parse("/policy".into(), text);
            assert_eq!(["one", "two"].map(|id| block(&policy, id).is_none()), run, "{text}");
            assert_eq!((policy.values.updates.agents, policy.problems.len()), (updates, problems), "{text}");
        }
    }
}
