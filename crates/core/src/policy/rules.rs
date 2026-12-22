//! The rules of the administrator, as their file has them.
//!
//! One that makes no sense is as strict as it can be, and so is every one while the file itself makes none.

use crate::error::{Error, log};
use api::{
    Time,
    policy::{Block, Fault, Policy, Rule, UpdateRule},
    rules::{AgentId, Items, Search, Service},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{ErrorKind, Read},
    path::PathBuf,
};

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

/// What a rule can say.
enum Says {
    /// `false` forbids.
    Switch,
    /// One of these, the strictest first. The first forbids.
    Word(&'static [&'static str]),
    Agents,
    Addresses,
    Search,
}

/// What a rule can say, and what it forbids, as a refusal begins.
fn about(rule: Rule) -> (Says, &'static str) {
    use Says::*;
    const UPDATES: Says = Word(&["off", "check", "auto"]);
    match rule {
        Rule::Analytics => (Word(&["off", "basic"]), "Sending how Boite is used"),
        Rule::UpdatesApp => (UPDATES, "Updating the app"),
        Rule::UpdatesServer => (UPDATES, "Updating Boite"),
        Rule::UpdatesAgents => (UPDATES, "Updating an agent"),
        Rule::ProvidersAllow | Rule::ProvidersDeny => (Agents, "This agent"),
        Rule::Gateway => (Switch, "A gateway"),
        Rule::GatewayAllowedBaseUrls => (Addresses, "A gateway at this address"),
        Rule::QuotaReads => (Switch, "Reading the limits of a plan"),
        Rule::PluginsInstall => (Switch, "Installing a plugin"),
        Rule::PluginsRecommended => (Switch, "Looking for new versions of plugins"),
        Rule::Mcp => (Switch, "An MCP server"),
        Rule::IssueReports => (Switch, "Reporting an issue"),
        Rule::Dictation => (Word(&["off", "local"]), "Dictation"),
        Rule::PreviewsRemoteResources => (Switch, "Loading something from elsewhere in a preview"),
        Rule::AgentBrowser => (Switch, "The browser of agents"),
        Rule::AgentBrowserSearchUrl => (Search, "Searching elsewhere"),
        Rule::AgentDesktop => (Switch, "The desktop of agents"),
        Rule::NetworkLan => (Switch, "Listening on the local network"),
        Rule::NetworkTailscaleServe => (Switch, "Serving Boite over Tailscale"),
        Rule::NetworkGroups => (Switch, "A group of machines"),
        Rule::NetworkContacts => (Switch, "A contact"),
        Rule::NetworkPush => (Switch, "Notifying a device"),
        Rule::PullRequests => (Switch, "Reading pull requests"),
        Rule::ModelPrices => (Switch, "Reading the prices of models"),
        Rule::MailTriggers => (Switch, "Reading a mailbox"),
        Rule::MochiRemoteAccess => (Switch, "Remote access to a mochi"),
    }
}

impl Says {
    /// The value as it is kept, if it is one of them.
    fn read(&self, value: &Value) -> Option<Value> {
        fn kept<T: DeserializeOwned + Serialize>(value: &Value) -> Option<Value> {
            serde_json::from_value::<T>(value.clone()).ok().map(|kept| json!(kept))
        }
        match self {
            Self::Switch => kept::<bool>(value),
            Self::Word(words) => words.iter().any(|word| value == word).then(|| value.clone()),
            Self::Agents => kept::<Items<AgentId, 1000>>(value),
            Self::Addresses => kept::<Items<Service, 1000>>(value),
            Self::Search => kept::<Search>(value),
        }
    }

    fn expected(&self) -> String {
        match self {
            Self::Switch => "true or false".into(),
            Self::Word(words) => words.iter().map(|word| format!("\"{word}\"")).collect::<Vec<_>>().join(" or "),
            Self::Agents => "a list of ids of agents".into(),
            Self::Addresses => "a list of http or https addresses".into(),
            Self::Search => "an https address with {query} where the words go".into(),
        }
    }
}

fn named(field: &str) -> Option<Rule> {
    Rule::ALL.iter().copied().find(|rule| rule.name() == field)
}

/// A rule as strict as it can be. What nobody can read could have named any agent and any address.
fn strictest(rule: Rule) -> (Rule, Value) {
    let rule = match rule {
        Rule::ProvidersDeny => Rule::ProvidersAllow,
        Rule::GatewayAllowedBaseUrls => Rule::Gateway,
        Rule::AgentBrowserSearchUrl => Rule::AgentBrowser,
        rule => rule,
    };
    let value = match about(rule).0 {
        Says::Switch => json!(false),
        Says::Word(words) => json!(words[0]),
        _ => json!([]),
    };
    (rule, value)
}

pub fn read() -> Rules {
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
        Ok(_) => Rules::parse(file, &text),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Rules { file, ..Rules::default() }
        }
        Err(error) => Rules::closed(file, &format!("cannot be read ({error})")),
    }
}

impl Rules {
    fn closed(file: String, why: &str) -> Self {
        let message = format!("{file} {why}. Every rule is as strict as it can be until it is fixed.");
        let fault = Fault { file: file.clone(), field: "(file)".into(), expected: "a JSON object".into(), message };
        let held = Rule::ALL.iter().map(|rule| strictest(*rule)).collect();
        Self { file, present: true, failed_closed: true, held, problems: vec![fault] }
    }

    fn parse(file: String, text: &str) -> Self {
        let all: Map<String, Value> = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(all) => all,
            Err(error) => return Self::closed(file, &format!("is not a JSON object ({error})")),
        };
        let mut rules = Self { file, present: true, ..Self::default() };
        let mut strict = vec![];
        for (name, value) in &all {
            match value {
                // An empty group says nothing, and one in the place of a rule is no value of it.
                Value::Object(inside) if !inside.is_empty() || named(name).is_none() => {
                    for (rule, value) in inside {
                        rules.take(&format!("{name}.{rule}"), value, &mut strict);
                    }
                }
                _ => rules.take(name, value, &mut strict),
            }
        }
        // Whatever else the file says of them.
        rules.held.extend(strict);
        rules
    }

    /// Takes one rule. If it makes no sense, all that it could have been about is `strict`.
    fn take(&mut self, field: &str, value: &Value, strict: &mut Vec<(Rule, Value)>) {
        let rule = named(field);
        if let Some(rule) = rule
            && let Some(kept) = about(rule).0.read(value)
        {
            self.held.insert(rule, kept);
            return;
        }
        let is_in = |group: &str, name: &str| name.strip_prefix(group).is_some_and(|rest| rest.starts_with('.'));
        let meant = Rule::ALL.iter().filter(|rule| {
            let name = rule.name();
            name == field || is_in(field, name) || is_in(name, field)
        });
        strict.extend(meant.map(|rule| strictest(*rule)));
        let within =
            Rule::ALL.iter().map(|rule| rule.name()).filter(|name| is_in(field, name)).collect::<Vec<_>>().join(", ");
        let expected = match rule.map(|rule| about(rule).0.expected()) {
            Some(one) if within.is_empty() => one,
            Some(one) => format!("{one}, or an object with {within}"),
            None if within.is_empty() => "a rule that Boite knows".into(),
            None => format!("an object with {within}"),
        };
        let value: String = value.to_string().chars().take(60).collect();
        let message = format!("{}: the rule {field} is {value}. Boite expected {expected}.", self.file);
        self.problems.push(Fault { file: self.file.clone(), field: field.into(), expected, message });
    }

    pub fn complain(&self) {
        self.problems.iter().for_each(|problem| log!("{}", problem.message));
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
            locked: self.held.iter().filter(|(_, value)| **value != json!(true)).map(|(rule, _)| *rule).collect(),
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
        serde_json::from_value(self.held.get(&rule)?.clone()).ok()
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
    fn gateway(&self, address: &str) -> Option<Rule> {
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

    pub fn refusal_of(&self, what: &str, rule: Rule) -> Error {
        let message = format!("{what} is blocked by your organization's policy, rule {rule} in {}.", self.file);
        let mut data = json!(self.block(rule));
        if matches!(rule, Rule::ProvidersAllow | Rule::ProvidersDeny) {
            data["disabled"] = json!(true);
        }
        Error::Because(message, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_that_makes_no_sense_is_strict() {
        // The file, what is said of it, and the fields that are wrong.
        let strict = Rules::closed(String::new(), "").told().values;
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
            (r#"{ "mcp": { "some": true } }"#, json!({ "mcp": false }), vec!["mcp.some"]),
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
                vec!["previews.remoteResources", "updates"],
            ),
            (r#"{ "gateway": {} }"#, json!({ "gateway": false }), vec!["gateway"]),
            (
                r#"{ "gateway": { "allowedBaseUrls": ["ftp://gw.example"] } }"#,
                json!({ "gateway": false }),
                vec!["gateway.allowedBaseUrls"],
            ),
            (
                r#"{ "gateway": { "allowedBaseUrls": ["https://gw.example"], "allowed": 1 } }"#,
                json!({ "gateway": false }),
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
            assert!(rules.failed_closed && rules.held == Rules::closed(String::new(), "").held, "{text}");
        }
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
