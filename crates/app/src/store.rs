//! What the window knows of the core: a copy that each [`Change`] it says makes, and nothing else does.

mod changes;
mod events;
mod news;
mod open;
mod requests;
mod threads;

pub use news::{Change, News, Said};
pub use open::{Conversation, Doing, Message};
pub use requests::{Request, Which};
pub use threads::Threads;

use crate::{chords::Chords, facts::Facts, mochis::Mochi, order::spoken, terminal::Shells};
use api::{
    Json, ProjectId, ThreadId,
    accounts::{Account, AccountStatus, Login},
    composer::Choice,
    mcp::SignIn,
    messages,
    projects::{Category, Project},
    providers::Provider,
    pulls::Badge,
    settings::ModelFavorite,
    steps::Step,
    threads::Thread,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Store {
    pub connected: bool,
    /// What the core is on, by its name.
    pub machine: String,
    /// What that core has and another may not, as it said when the window came to it.
    pub features: Map<String, Value>,
    /// The projects were heard: that there is none means it.
    pub listed: bool,
    pub projects: Vec<Project>,
    pub categories: Vec<Category>,
    pub accounts: Vec<Account>,
    pub providers: Vec<Provider>,
    /// The agents whose models were asked for: those of the list are only what they are known for.
    pub asked: HashSet<String>,
    /// The keys of its commands.
    pub chords: Chords,
    /// The conversations in whose box something waits to be sent.
    pub unsent: HashSet<ThreadId>,
    /// The terminals that this window shows.
    pub shells: Shells,
    /// The settings by their names, and those of this window as `window`.
    pub settings: Map<String, Value>,
    /// What the page in view asked for.
    pub facts: Facts,
    /// The sign-ins that run, and how the last ones ended.
    pub logins: Vec<Login>,
    /// Where the sign-in of each MCP server stands.
    pub signs: Vec<SignIn>,
    /// The models marked with a star, in their order.
    pub favorites: Vec<ModelFavorite>,
    pub mochis: Vec<Mochi>,
    pub threads: Threads,
    /// What the person chose last for a conversation, and how many choices the core did not answer yet. What it says
    /// meanwhile is about an older one.
    pub choosing: HashMap<ThreadId, (usize, Choice)>,
    /// What waits on the person, whatever its conversation, the newest first.
    pub requests: Vec<Request>,
    /// The pull request of each conversation that was asked about, and what the turn of each of those at work did.
    /// Both are forgotten when it stops: what it did may have changed them.
    pub pulls: HashMap<ThreadId, Option<Badge>>,
    pub steps: HashMap<ThreadId, Vec<Step>>,
    /// Another number each time something of a list changes, never of what is said in a conversation.
    pub version: u64,
    /// The conversation on screen.
    pub open: Option<Conversation>,
    /// What went wrong last, until it is dismissed.
    pub problem: Option<String>,
}

/// The records of a list this build can read.
pub fn readable<T: DeserializeOwned>(list: &[Json<T>]) -> Vec<T> {
    list.iter().filter_map(|item| item.read().ok()).collect()
}

/// The messages of a page.
pub fn page(messages: &[Json<messages::Message>]) -> Vec<Message> {
    readable(messages).into_iter().map(Message::from).collect()
}

impl Store {
    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    pub fn thread(&self, id: ThreadId) -> Option<&Thread> {
        self.threads.get(id)
    }

    /// The conversation a subagent works for, or the conversation itself.
    pub fn root(&self, mut id: ThreadId) -> ThreadId {
        while let Some(parent) = self.thread(id).and_then(|thread| thread.parent_thread_id) {
            id = parent;
        }
        id
    }

    pub fn pull(&self, id: ThreadId) -> Option<&Badge> {
        self.pulls.get(&id)?.as_ref()
    }

    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    /// The agents to choose from: those that can run on an account, and the one in use. All of them when none can.
    pub fn offered<'a>(&'a self, used: &'a str) -> impl Iterator<Item = &'a Provider> {
        let ready = |agent: &Provider| {
            let mut own = self.accounts.iter().filter(|account| account.provider_id == agent.id);
            let free = agent.sign_in_optional == Some(true);
            agent.available
                && own.any(|account| match account.status {
                    AccountStatus::Ok => true,
                    AccountStatus::Unknown | AccountStatus::Error => free,
                    AccountStatus::Unauthenticated => false,
                })
        };
        let any = self.providers.iter().any(|agent| agent.enabled && ready(agent));
        self.providers.iter().filter(move |agent| agent.enabled && (!any || ready(agent) || agent.id == used))
    }

    pub fn account(&self, provider: &str) -> Option<&Account> {
        self.accounts.iter().find(|account| account.provider_id == provider)
    }

    /// Whether a model has a star.
    pub fn favorite(&self, provider: &str, model: &str) -> bool {
        self.favorites.iter().any(|star| star.provider_id.0 == provider && star.model.id.0 == model)
    }

    /// The name of an agent, or what identifies it when it is gone.
    pub fn agent<'a>(&'a self, provider: &'a str) -> &'a str {
        self.provider(provider).map_or(provider, |provider| &provider.short_name)
    }

    /// The conversation the person spoke in last, which a new one takes its choices from. Those of mochis and
    /// subagents run on what somebody else chose.
    pub fn last(&self) -> Option<&Thread> {
        let own = |thread: &&Thread| thread.parent_thread_id.is_none() && thread.agent_session_id.is_none();
        self.threads.iter().filter(own).max_by_key(|thread| spoken(thread))
    }
}
