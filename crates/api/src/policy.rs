//! What the administrator of a machine decided for everyone on it. Only their file changes it.

use crate::{
    Audience::Everyone,
    DEVICE, Empty, Time,
    call::{events, methods},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;

methods! {
    Get = "policy.get" (Empty) -> Policy, DEVICE;
}

events! {
    Changed = "policy.changed", |_| Everyone, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Changed(pub Policy);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    /// The file, or where one would be.
    pub file: String,
    pub present: bool,
    /// What the rules say, as the file has them: `updates.agents` is `agents` in `updates`. One that is not there
    /// leaves the choice to the person.
    pub values: Map<String, Value>,
    /// The rules that take something from the person.
    pub locked: Vec<Rule>,
    pub problems: Vec<Fault>,
    /// The file makes no sense, so every rule is as strict as it can be.
    pub failed_closed: bool,
    pub read_at: Time,
}

/// One line for each rule, in the order in which the clients show them.
macro_rules! rules {
    ($($(#[$about:meta])* $rule:ident = $name:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Rule {
            $($(#[$about])* #[serde(rename = $name)] $rule,)*
        }

        impl Rule {
            pub const ALL: &[Self] = &[$(Self::$rule),*];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$rule => $name,)*
                }
            }
        }
    };
}

rules! {
    Analytics = "analytics";
    /// How the app on this machine is updated, as an [`UpdateRule`].
    UpdatesApp = "updates.app";
    /// The same for the core.
    UpdatesServer = "updates.server";
    /// The same for the agents.
    UpdatesAgents = "updates.agents";
    /// The agents that may run. No others may.
    ProvidersAllow = "providers.allow";
    /// Those that may not, even when they are allowed.
    ProvidersDeny = "providers.deny";
    Gateway = "gateway";
    /// Where a gateway may be: what its address begins with.
    GatewayAllowedBaseUrls = "gateway.allowedBaseUrls";
    /// Whether an account may ask how far its plan is.
    QuotaReads = "quotaReads";
    PluginsInstall = "plugins.install";
    PluginsRecommended = "plugins.recommended";
    /// Whether agents may have the MCP servers of the person.
    Mcp = "mcp";
    IssueReports = "issueReports";
    /// `local` keeps the voice on the machine.
    Dictation = "dictation";
    /// Whether a page of a project may load something from elsewhere.
    PreviewsRemoteResources = "previews.remoteResources";
    AgentBrowser = "agentBrowser";
    /// Where words in an address bar are searched for.
    AgentBrowserSearchUrl = "agentBrowser.searchUrl";
    AgentDesktop = "agentDesktop";
    NetworkLan = "network.lan";
    NetworkTailscaleServe = "network.tailscaleServe";
    NetworkGroups = "network.groups";
    NetworkContacts = "network.contacts";
    NetworkPush = "network.push";
    PullRequests = "pullRequests";
    ModelPrices = "modelPrices";
    MailTriggers = "mailTriggers";
    /// Whether an outside agent may reach a mochi.
    MochiRemoteAccess = "mochiRemoteAccess";
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateRule {
    /// Boite does not even look for them.
    Off,
    /// It shows them, and the person installs them.
    Check,
    /// It installs them.
    Auto,
}

/// One thing wrong with a file somebody wrote: what is there, and what it should say.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fault {
    pub file: String,
    pub field: String,
    pub expected: String,
    pub message: String,
}

/// The rule that forbids something, and where it is written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub policy: Rule,
    pub file: String,
}
