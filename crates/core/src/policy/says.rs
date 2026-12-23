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
    /// One of these, the strictest first. The first forbids.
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

    pub fn expected(&self) -> String {
        match self {
            Self::Switch => "true or false".into(),
            Self::Word(words) => words.iter().map(|word| format!("\"{word}\"")).collect::<Vec<_>>().join(" or "),
            Self::Agents => "a list of ids of agents".into(),
            Self::Addresses => "a list of http or https addresses".into(),
            Self::Search => "an https address with {query} where the words go".into(),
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
        Says::Word(words) => json!(words[0]),
        _ => json!([]),
    };
    (rule, value)
}
