//! Each rule of the administrator: what it can say, and what it forbids.

use api::{
    policy::Rule,
    rules::{AgentId, Items, Search, Service},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// What a rule can say.
pub enum Says {
    /// `false` forbids.
    Switch,
    /// One of these. `off` forbids.
    Word(&'static [&'static str]),
    Agents,
    Addresses,
    Search,
}

/// What a rule can say, and what it forbids, as a refusal begins.
pub fn about(rule: Rule) -> (Says, &'static str) {
    use Says::*;
    const UPDATES: Says = Word(&["off", "check", "auto"]);
    match rule {
        Rule::Analytics => (Word(&["off", "basic"]), "Usage analytics"),
        Rule::UpdatesApp => (UPDATES, "Desktop app updates"),
        Rule::UpdatesServer => (UPDATES, "Server updates"),
        Rule::UpdatesAgents => (UPDATES, "Agent updates"),
        Rule::ProvidersAllow | Rule::ProvidersDeny => (Agents, "This provider"),
        Rule::Gateway => (Switch, "The subscription gateway"),
        Rule::GatewayAllowedBaseUrls => (Addresses, "This gateway address"),
        Rule::QuotaReads => (Switch, "Quota reads"),
        Rule::PluginsInstall => (Switch, "Plugin installs"),
        Rule::PluginsRecommended => (Switch, "Recommended plugin checks"),
        Rule::Mcp => (Switch, "Boite-managed MCP servers"),
        Rule::IssueReports => (Switch, "Issue reports"),
        Rule::Dictation => (Word(&["local", "off"]), "Dictation"),
        Rule::PreviewsRemoteResources => (Switch, "Remote resources in previews"),
        Rule::AgentBrowser => (Switch, "The agent browser"),
        Rule::AgentBrowserSearchUrl => (Search, "This search address"),
        Rule::AgentDesktop => (Switch, "The agent desktop"),
        Rule::NetworkLan => (Switch, "Listening on the local network"),
        Rule::NetworkTailscaleServe => (Switch, "Tailscale HTTPS serving"),
        Rule::NetworkGroups => (Switch, "Groups"),
        Rule::NetworkContacts => (Switch, "Contacts"),
        Rule::NetworkPush => (Switch, "Push notifications"),
        Rule::PullRequests => (Switch, "Pull request reads"),
        Rule::ModelPrices => (Switch, "Model price updates"),
        Rule::MailTriggers => (Switch, "Mail triggers"),
        Rule::MochiRemoteAccess => (Switch, "Remote access to mochis"),
    }
}

impl Says {
    /// The value as it is kept, if it is one of them.
    pub fn read(&self, value: &Value) -> Option<Value> {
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

    /// The first of a list of addresses that is none: where it is, what it is, and what was expected.
    pub fn first_wrong<'a>(&self, value: &'a Value) -> Option<(usize, &'a Value, &'static str)> {
        let items = value.as_array().filter(|_| matches!(self, Self::Addresses))?;
        let is_wrong = |item: &&Value| serde_json::from_value::<Service>((*item).clone()).is_err();
        let (at, item) = items.iter().enumerate().find(|(_, item)| is_wrong(item))?;
        Some((at, item, "an http(s) URL"))
    }

    pub fn expected(&self) -> String {
        match self {
            Self::Switch => "true or false".into(),
            Self::Word(words) => words.iter().map(|word| format!("\"{word}\"")).collect::<Vec<_>>().join(" or "),
            Self::Agents => "an array of provider ids".into(),
            Self::Addresses => "an array of http(s) URLs".into(),
            Self::Search => "an https URL with {query} where the search text goes".into(),
        }
    }
}

/// A rule as strict as it can be. What nobody can read could have named any agent and any address.
pub fn strictest(rule: Rule) -> (Rule, Value) {
    let rule = match rule {
        Rule::ProvidersDeny => Rule::ProvidersAllow,
        Rule::GatewayAllowedBaseUrls => Rule::Gateway,
        Rule::AgentBrowserSearchUrl => Rule::AgentBrowser,
        rule => rule,
    };
    let value = match about(rule).0 {
        Says::Switch => json!(false),
        Says::Word(_) => json!("off"),
        _ => json!([]),
    };
    (rule, value)
}
