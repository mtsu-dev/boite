//! The rules of the administrator, as their file has them.
//!
//! One that makes no sense is as strict as it can be, and so is every one while the file itself makes none.

use super::says::{about, strictest};
use crate::{error::Error, logs::story, words};
use api::{
    Time,
    logs::Level,
    policy::{Block, Fault, Policy, Rule, UpdateRule},
    telemetry::Mode,
};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, env, fs, io::ErrorKind, iter, path::PathBuf};

/// Far more than every rule takes.
const MOST: u64 = 256 << 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    /// Where they are, or would be.
    file: String,
    present: bool,
    failed_closed: bool,
    held: BTreeMap<Rule, Value>,
    problems: Vec<Fault>,
}

fn named(field: &str) -> Option<Rule> {
    Rule::ALL.iter().copied().find(|rule| rule.name() == field)
}

/// The names at the top of the file.
fn names() -> String {
    let mut names: Vec<_> = Rule::ALL.iter().filter_map(|rule| rule.name().split('.').next()).collect();
    names.dedup();
    names.join(", ")
}

/// What a value is, as a problem names it.
fn shape(value: &Value) -> String {
    match value {
        Value::Array(_) => "an array".into(),
        Value::Object(_) => "an object".into(),
        Value::String(text) if text.chars().count() > 60 => json!(format!("{}...", words::start(text, 60))).to_string(),
        value => value.to_string(),
    }
}

/// Where they may be: the place of this system, and the one that was named to this core alone.
pub fn places() -> impl Iterator<Item = PathBuf> {
    iter::once(host::machine::policy()).chain(env::var_os("BOITE_POLICY_FILE").map(PathBuf::from))
}

pub fn read() -> Rules {
    let usual = host::machine::policy();
    let file = match env::var_os("BOITE_POLICY_FILE") {
        // For servers and tests. One that may be there and cannot be looked at counts as there.
        Some(named) if !usual.try_exists().unwrap_or(true) => PathBuf::from(named),
        _ => usual,
    };
    let read = fs::metadata(&file).and_then(|about| match about.len() {
        size @ ..=MOST => fs::read(&file).map(|text| (size, text)),
        size => Ok((size, vec![])),
    });
    let file = file.to_string_lossy().into_owned();
    match read {
        Ok((size, _)) if size > MOST => {
            Rules::closed(file, "a readable JSON file", &format!("the file is {size} bytes, more than {MOST}"))
        }
        Ok((_, text)) => Rules::parse(file, &String::from_utf8_lossy(&text)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Rules { file, ..Rules::default() }
        }
        Err(error) => Rules::closed(file, "a readable JSON file", &format!("the file cannot be read ({error})")),
    }
}

impl Rules {
    fn closed(file: String, expected: &str, why: &str) -> Self {
        let message = format!("{file}: {why}; every policy key takes its strictest value until it is fixed");
        let fault = Fault { file: file.clone(), field: "(file)".into(), expected: expected.into(), message };
        let held = Rule::ALL.iter().map(|rule| strictest(*rule)).collect();
        Self { file, present: true, failed_closed: true, held, problems: vec![fault] }
    }

    fn parse(file: String, text: &str) -> Self {
        let why = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(Value::Object(all)) => {
                let mut rules = Self { file, present: true, ..Self::default() };
                all.iter().for_each(|(name, value)| rules.take(name, value));
                return rules;
            }
            Ok(other) => format!("the file holds {}, not a JSON object", shape(&other)),
            Err(error) => format!("not valid JSON ({error})"),
        };
        Self::closed(file, "a JSON object", &why)
    }

    /// Takes one rule, or a group of them.
    fn take(&mut self, name: &str, value: &Value) {
        let group: Vec<_> = Rule::ALL
            .iter()
            .filter_map(|rule| Some((*rule, rule.name().strip_prefix(name)?.strip_prefix('.')?)))
            .collect();
        match named(name) {
            Some(rule) if group.is_empty() || value.is_boolean() => return self.keep(rule, Some(value)),
            None if group.is_empty() => return self.wrong(name, &format!("one of {}", names()), "an unknown key"),
            _ => {}
        }
        let Some(inside) = value.as_object() else {
            let names: Vec<_> = group.iter().map(|(_, name)| *name).collect();
            self.wrong(name, &format!("an object with {}", names.join(", ")), &shape(value));
            return self.held.extend(group.iter().map(|(rule, _)| strictest(*rule)));
        };
        for unknown in inside.keys().filter(|key| group.iter().all(|(_, name)| name != key)) {
            let names: Vec<_> = group.iter().map(|(rule, _)| rule.name()).collect();
            self.wrong(&format!("{name}.{unknown}"), &format!("one of {}", names.join(", ")), "an unknown key");
        }
        for (rule, short) in group {
            let value = inside.get(short);
            // What is also a switch has to say where it is open.
            if value.is_some() || named(name).is_some() {
                self.keep(rule, value);
            }
        }
    }

    /// One that makes no sense is as strict as it can be.
    fn keep(&mut self, rule: Rule, value: Option<&Value>) {
        let says = about(rule).0;
        if let Some(kept) = value.and_then(|value| says.read(value)) {
            self.held.insert(rule, kept);
            return;
        }
        let got = value.map_or("missing".into(), shape);
        match value.and_then(|value| says.first_wrong(value)) {
            Some((at, item, expected)) => self.wrong(&format!("{}[{at}]", rule.name()), expected, &shape(item)),
            None => self.wrong(rule.name(), &says.expected(), &got),
        }
        self.held.extend([strictest(rule)]);
    }

    fn wrong(&mut self, field: &str, expected: &str, got: &str) {
        let message = format!("{}: {field} is {got}; expected {expected}", self.file);
        self.problems.push(Fault { file: self.file.clone(), field: field.into(), expected: expected.into(), message });
    }

    pub fn complain(&self) {
        if !self.present {
            return;
        }
        let closed = if self.failed_closed { ", failed closed" } else { "" };
        let locked = self.locked().iter().map(|rule| rule.name()).collect::<Vec<_>>().join(",");
        let level = if self.problems.is_empty() { Level::Info } else { Level::Warn };
        let message = format!("Admin policy read from {}: {} keys in force{closed}", self.file, self.locked().len());
        let data = json!({ "locked": locked, "problems": self.problems.len(), "failedClosed": self.failed_closed });
        story::told(level, "policy", "policy.read", message, data);
        for Fault { field, expected, message, .. } in self.problems.iter().take(20) {
            let message = format!("Admin policy problem: {message}");
            story::told(Level::Warn, "policy", "policy.read", message, json!({ "field": field, "expected": expected }));
        }
    }

    /// The rules that take something away.
    fn locked(&self) -> Vec<Rule> {
        self.held.iter().filter(|(_, value)| **value != json!(true)).map(|(rule, _)| *rule).collect()
    }

    /// What the clients are told.
    pub fn told(&self) -> Policy {
        let mut values = Map::new();
        for (rule, value) in &self.held {
            match rule.name().split_once('.') {
                None => drop(values.insert(rule.name().into(), value.clone())),
                // A group that is closed as a whole says nothing more.
                Some((group, name)) => {
                    if let Value::Object(group) = values.entry(group).or_insert_with(|| json!({})) {
                        group.insert(name.into(), value.clone());
                    }
                }
            }
        }
        Policy {
            file: self.file.clone(),
            present: self.present,
            values,
            locked: self.locked(),
            problems: self.problems.clone(),
            failed_closed: self.failed_closed,
            read_at: Time::now(),
        }
    }

    pub fn forbids(&self, rule: Rule) -> bool {
        self.held.get(&rule) == Some(&strictest(rule).1)
    }

    /// Whether the file says anything of it.
    pub fn speaks_of(&self, rule: Rule) -> bool {
        self.held.contains_key(&rule)
    }

    /// How something is updated, if that is decided.
    pub fn update(&self, rule: Rule) -> Option<UpdateRule> {
        api::from_value(self.held.get(&rule)?).ok()
    }

    pub fn analytics(&self) -> Option<Mode> {
        api::from_value(self.held.get(&Rule::Analytics)?).ok()
    }

    fn has(&self, rule: Rule, is_it: impl Fn(&str) -> bool) -> Option<bool> {
        Some(self.held.get(&rule)?.as_array()?.iter().filter_map(Value::as_str).any(is_it))
    }

    /// The rule that keeps an agent from running, if there is one.
    pub fn agent(&self, id: &str) -> Option<Rule> {
        let is_it = |name: &str| name.eq_ignore_ascii_case(id);
        if self.has(Rule::ProvidersAllow, is_it) == Some(false) {
            return Some(Rule::ProvidersAllow);
        }
        (self.has(Rule::ProvidersDeny, is_it) == Some(true)).then_some(Rule::ProvidersDeny)
    }

    /// The rule that closes a gateway, if there is one.
    pub fn gateway(&self, address: &str) -> Option<Rule> {
        if self.forbids(Rule::Gateway) {
            return Some(Rule::Gateway);
        }
        // A server may read these as the folder above.
        let climbs = address.to_lowercase().replace("%2e", ".").contains("/..");
        let starts = |allowed: &str| {
            !climbs && address.strip_prefix(allowed).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        (self.has(Rule::GatewayAllowedBaseUrls, starts) == Some(false)).then_some(Rule::GatewayAllowedBaseUrls)
    }

    /// The settings that are not for the person to choose: the rule about each, and what it says in place of `chosen`.
    pub fn decided(&self, chosen: &Map<String, Value>) -> Vec<(&'static str, Rule, Value)> {
        let closed = |rule| self.forbids(rule).then_some(false);
        let update = |rule| self.update(rule).map(|rule| rule == UpdateRule::Auto);
        let (groups, app, agents) = (Rule::NetworkGroups, Rule::UpdatesApp, Rule::UpdatesAgents);
        let switches = [
            ("listenOnLan", Rule::NetworkLan, closed(Rule::NetworkLan)),
            ("groupThreads", groups, closed(groups)),
            ("groupBots", groups, closed(groups)),
            ("groupBuilds", groups, closed(groups)),
            ("autoInstallUpdates", app, update(app)),
            ("autoUpdateHarnesses", agents, update(agents)),
        ];
        let mut decided: Vec<_> =
            switches.into_iter().filter_map(|(name, rule, value)| Some((name, rule, json!(value?)))).collect();
        if let Some(gateway) = chosen.get("subscriptionProxy").filter(|gateway| gateway["enabled"] == true)
            && let Some(rule) = self.gateway(gateway["baseUrl"].as_str().unwrap_or_default())
        {
            let mut off = gateway.clone();
            off["enabled"] = json!(false);
            decided.push(("subscriptionProxy", rule, off));
        }
        decided
    }

    pub fn block(&self, rule: Rule) -> Block {
        Block { policy: rule, file: self.file.clone() }
    }

    /// Why something that a rule forbids does not happen here.
    pub fn refusal(&self, rule: Rule) -> Error {
        self.refusal_of(about(rule).1, rule)
    }

    /// The same, about one thing among those that the rule is about.
    pub fn refusal_about(&self, rule: Rule, detail: &str) -> Error {
        self.refusal_of(&format!("{} ({detail})", about(rule).1), rule)
    }

    pub fn refusal_of(&self, what: &str, rule: Rule) -> Error {
        Error::Because(format!("{what}: {}", self.blocked(rule)), json!(self.block(rule)))
    }

    /// The interface looks for these words, and takes the key and the file out of them.
    pub fn blocked(&self, rule: Rule) -> String {
        format!("blocked by your organization's policy, key {rule} in {}", self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_that_makes_no_sense_is_strict() {
        // The file, what is said of it, and the fields that are wrong.
        let strict = Rules::closed(String::new(), "", "").told().values;
        let all = json!({
            "analytics": "off", "updates": { "app": "off", "server": "off", "agents": "off" },
            "providers": { "allow": [] }, "gateway": false, "quotaReads": false,
            "plugins": { "install": false, "recommended": false }, "mcp": false, "issueReports": false,
            "dictation": "off", "previews": { "remoteResources": false }, "agentBrowser": false, "agentDesktop": false,
            "network": { "lan": false, "tailscaleServe": false, "groups": false, "contacts": false, "push": false },
            "pullRequests": false, "modelPrices": false, "mailTriggers": false, "mochiRemoteAccess": false
        });
        assert_eq!(json!(strict), all);
        let same = |text: &str| (serde_json::from_str::<Value>(text).unwrap(), vec![]);
        let kept = [
            r#"{}"#,
            r#"{ "analytics": "basic", "dictation": "local", "mcp": true }"#,
            r#"{ "updates": { "agents": "check", "app": "auto" }, "providers": { "allow": ["one"], "deny": ["two"] } }"#,
            r#"{ "gateway": { "allowedBaseUrls": ["https://gw.example/v1"] } }"#,
            r#"{ "agentBrowser": { "searchUrl": "https://find.example/?q={query}" } }"#,
        ];
        let written = [
            (r#"{ "updates": {} }"#, json!({}), vec![]),
            (r#"{ "providers": { "deny": ["One", "one"] } }"#, json!({ "providers": { "deny": ["one"] } }), vec![]),
            (
                r#"{ "gateway": { "allowedBaseUrls": ["HTTPS://GW.example:443/v1/"] } }"#,
                json!({ "gateway": { "allowedBaseUrls": ["https://gw.example/v1"] } }),
                vec![],
            ),
            (r#"{ "telemetry": false, "mcp": false }"#, json!({ "mcp": false }), vec!["telemetry"]),
            (r#"{ "mcp": "no" }"#, json!({ "mcp": false }), vec!["mcp"]),
            (r#"{ "mcp": { "some": true } }"#, json!({ "mcp": false }), vec!["mcp"]),
            (r#"{ "dictation": "cloud" }"#, json!({ "dictation": "off" }), vec!["dictation"]),
            (
                r#"{ "providers": { "allow": ["one"], "deny": ["two", 2] } }"#,
                json!({ "providers": { "allow": [] } }),
                vec!["providers.deny"],
            ),
            (r#"{ "providers": ["one"] }"#, json!({ "providers": { "allow": [] } }), vec!["providers"]),
            (
                r#"{ "updates": "auto", "previews": { "remoteResources": 0 } }"#,
                json!({
                    "updates": { "app": "off", "server": "off", "agents": "off" },
                    "previews": { "remoteResources": false }
                }),
                vec!["updates", "previews.remoteResources"],
            ),
            (r#"{ "gateway": {} }"#, json!({ "gateway": false }), vec!["gateway.allowedBaseUrls"]),
            (
                r#"{ "gateway": { "allowedBaseUrls": ["ftp://gw.example"] } }"#,
                json!({ "gateway": false }),
                vec!["gateway.allowedBaseUrls[0]"],
            ),
            (
                r#"{ "gateway": { "allowedBaseUrls": ["https://gw.example"], "allowed": 1 } }"#,
                json!({ "gateway": { "allowedBaseUrls": ["https://gw.example"] } }),
                vec!["gateway.allowed"],
            ),
            (
                r#"{ "agentBrowser": { "searchUrl": "https://find.example" } }"#,
                json!({ "agentBrowser": false }),
                vec!["agentBrowser.searchUrl"],
            ),
        ];
        let kept = kept.map(|text| {
            let (values, wrong) = same(text);
            (text, values, wrong)
        });
        for (text, values, wrong) in kept.into_iter().chain(written) {
            let told = Rules::parse("/policy".into(), text).told();
            let fields: Vec<_> = told.problems.iter().map(|problem| &*problem.field).collect();
            assert_eq!((json!(told.values), fields, told.failed_closed), (values, wrong, false), "{text}");
        }
        for text in ["", "[]", "{ \"mcp\":"] {
            let rules = Rules::parse("/policy".into(), text);
            assert!(rules.failed_closed && rules.held == Rules::closed(String::new(), "", "").held, "{text}");
        }
    }

    #[test]
    fn a_problem_says_what_is_there_and_what_was_expected() {
        let long = "x".repeat(70);
        for (text, message) in [
            (
                "[]",
                "the file holds an array, not a JSON object; every policy key takes its strictest value until it is fixed",
            ),
            (r#"{ "mcp": "no" }"#, r#"mcp is "no"; expected true or false"#),
            (r#"{ "updates": 1 }"#, "updates is 1; expected an object with app, server, agents"),
            (r#"{ "updates": { "app": null } }"#, r#"updates.app is null; expected "off" or "check" or "auto""#),
            (
                r#"{ "plugins": { "some": 1 } }"#,
                "plugins.some is an unknown key; expected one of plugins.install, plugins.recommended",
            ),
            (r#"{ "gateway": {} }"#, "gateway.allowedBaseUrls is missing; expected an array of http(s) URLs"),
            (
                r#"{ "gateway": { "allowedBaseUrls": [{}] } }"#,
                "gateway.allowedBaseUrls[0] is an object; expected an http(s) URL",
            ),
            (
                &*format!(r#"{{ "dictation": "{long}" }}"#),
                &*format!(r#"dictation is "{}..."; expected "local" or "off""#, &long[..60]),
            ),
        ] {
            assert_eq!(Rules::parse("/policy".into(), text).problems[0].message, format!("/policy: {message}"));
        }
        let unknown = Rules::parse("/policy".into(), r#"{ "telemetry": false }"#);
        assert!(unknown.problems[0].message.starts_with(
            "/policy: telemetry is an unknown key; expected one of analytics, updates, providers, gateway, quotaReads,"
        ));
    }

    #[test]
    fn a_gateway_is_where_the_rule_lets_it_be() {
        let rules = |text: &str| Rules::parse("/policy".into(), text);
        let some = rules(r#"{ "gateway": { "allowedBaseUrls": ["https://gw.example/v1"] } }"#);
        for (address, is_open) in [
            ("https://gw.example/v1", true),
            ("https://gw.example/v1/team", true),
            ("https://gw.example/v10", false),
            ("https://gw.example", false),
            ("http://gw.example/v1", false),
            ("https://gw.example/v1/../other", false),
            ("https://gw.example/v1/%2E%2e/other", false),
        ] {
            assert_eq!(some.gateway(address).is_none(), is_open, "{address}");
        }
        assert_eq!(rules(r#"{ "gateway": false }"#).gateway("https://gw.example"), Some(Rule::Gateway));
        assert_eq!(rules("{}").gateway("https://gw.example"), None);
    }
}
