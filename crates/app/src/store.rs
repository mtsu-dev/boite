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

use crate::{
    chords::Chords,
    desk::away::Away,
    drafts::Entry,
    facts::Facts,
    habits::{Control, Hidden},
    incidents::Register,
    mochis::Mochi,
    order::spoken,
    panel::Typed,
    terminal::Shells,
    toasts::Problems,
};
use api::{
    Json, MailboxId, ProjectId, ThreadId,
    accounts::{Account, AccountStatus, Login},
    activity::ActivityKind,
    composer::Choice,
    core::Endpoint,
    mcp::SignIn,
    messages,
    moves::Target,
    projects::{Category, Project, ProjectKind},
    providers::Provider,
    pulls::Badge,
    secrets::{SecretHeld, SecretRequest},
    settings::ModelFavorite,
    steps::Step,
    threads::Thread,
    usage::Past,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// Where a conversation can go, or why nobody knows.
pub type Targets = Result<Vec<Target>, String>;

#[derive(Default)]
pub struct Store {
    pub connected: bool,
    /// Why it is not, or why the core it is connected to says nothing.
    pub away: Away,
    /// That the window broke the last time, to say once the core is there.
    pub broke: Option<String>,
    /// An icon beside the clock brings the window back.
    pub tray: bool,
    /// What names the core, whatever machine it is on.
    pub core: String,
    /// What the core is on, by its name.
    pub machine: String,
    pub os: String,
    /// What that core has and another may not, as it said when the window came to it.
    pub features: Map<String, Value>,
    /// How it follows the programs of an agent, in its words.
    pub tracking: Value,
    /// Where it answers.
    pub endpoint: Option<Endpoint>,
    /// The projects were heard: that there is none means it.
    pub listed: bool,
    pub projects: Vec<Project>,
    pub categories: Vec<Category>,
    pub accounts: Vec<Account>,
    pub providers: Vec<Provider>,
    /// The accounts, then the agents, then the conversations, were heard: that there is none means it.
    pub heard: [bool; 3],
    /// The buttons that the person put away.
    pub hidden: Hidden,
    /// The agents whose models were asked for: those of the list are only what they are known for.
    pub asked: HashSet<String>,
    /// The keys of its commands.
    pub chords: Chords,
    /// The conversations in whose box something waits to be sent.
    pub unsent: HashSet<ThreadId>,
    /// The conversations that are written and not sent, the newest first.
    pub drafts: Vec<Entry>,
    /// The terminals that this window shows.
    pub shells: Shells,
    /// What is typed in the files and not saved.
    pub typed: Typed,
    /// What is left of the model in use shows at the foot of the list.
    pub pinned: bool,
    /// The settings by their names, and those of this window as `window`.
    pub settings: Map<String, Value>,
    /// How many turns ended since the window opened.
    pub turns: u64,
    /// What the page in view asked for.
    pub facts: Facts,
    /// The programs whose windows the agents of each project may see.
    pub allowed: HashMap<ProjectId, Result<api::windows::Allowed, String>>,
    /// The sign-ins that run, and how the last ones ended.
    pub logins: Vec<Login>,
    /// Where the sign-in of each MCP server stands.
    pub signs: Vec<SignIn>,
    /// The models marked with a star, in their order.
    pub favorites: Vec<ModelFavorite>,
    pub mochis: Vec<Mochi>,
    /// Those of the projects, while their page is open.
    pub incidents: Register,
    pub threads: Threads,
    /// What the person chose last for a conversation, and how many choices the core did not answer yet. What it says
    /// meanwhile is about an older one.
    pub choosing: HashMap<ThreadId, (usize, Choice)>,
    /// What waits on the person, whatever its conversation, the newest first.
    pub requests: Vec<Request>,
    /// The keys that agents wait for, the first that was asked for first, and those that conversations hold.
    pub secrets: Vec<SecretRequest>,
    pub held: Vec<SecretHeld>,
    /// The pull request of each conversation that was asked about, and what the turn of each of those at work did.
    /// Both are forgotten when it stops: what it did may have changed them.
    pub pulls: HashMap<ThreadId, Option<Badge>>,
    pub steps: HashMap<ThreadId, Vec<Step>>,
    /// Another number each time something of a list changes, never of what is said in a conversation.
    pub version: u64,
    /// The core said which conversations were put away, of all projects.
    pub archive: bool,
    /// Where a conversation can go in the group, once the core said it.
    pub targets: Option<(ThreadId, Option<Targets>)>,
    /// The conversation on screen.
    pub open: Option<Conversation>,
    /// What was spent today, once it was asked for. It stays until the core says it again.
    pub today: Option<Result<Past, String>>,
    /// What went wrong, until it is dismissed.
    pub problems: Problems,
    /// A goal or a loop that is out of sight, and removed unless it is taken back.
    pub leaving: Option<(ThreadId, ActivityKind)>,
    /// The mailbox whose page of sign-in the person went to.
    pub mailbox: Option<MailboxId>,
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

    /// The project of the conversations that are about none, once there was one.
    pub fn apart(&self) -> Option<ProjectId> {
        self.projects.iter().find(|project| project.kind == Some(ProjectKind::Drafts)).map(|project| project.id)
    }

    /// Whether the window has this button.
    pub fn shows(&self, control: Control) -> bool {
        !self.hidden.0.contains(&control)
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

    /// Whether the core said which agents there are, and on which accounts.
    pub fn knows_agents(&self) -> bool {
        self.heard[..2] == [true; 2]
    }

    /// Whether an agent is on, there, and signed in to an account when it needs one.
    pub fn is_ready(&self, agent: &Provider) -> bool {
        let mut own = self.accounts.iter().filter(|account| account.provider_id == agent.id);
        let free = agent.sign_in_optional == Some(true);
        agent.enabled
            && agent.available
            && own.any(|account| match account.status {
                AccountStatus::Ok => true,
                AccountStatus::Unknown | AccountStatus::Error => free,
                AccountStatus::Unauthenticated => false,
            })
    }

    /// The agents to choose from: those that can run on an account, and the one in use. All of them when none can.
    pub fn offered<'a>(&'a self, used: &'a str) -> impl Iterator<Item = &'a Provider> {
        let any = self.providers.iter().any(|agent| self.is_ready(agent));
        self.providers.iter().filter(move |agent| agent.enabled && (!any || self.is_ready(agent) || agent.id == used))
    }

    /// The account of an agent that is the most likely to run.
    pub fn account(&self, provider: &str) -> Option<&Account> {
        let own = self.accounts.iter().filter(|account| account.provider_id == provider);
        own.min_by_key(|account| match account.status {
            AccountStatus::Ok => 0,
            AccountStatus::Unknown => 1,
            AccountStatus::Error => 2,
            AccountStatus::Unauthenticated => 3,
        })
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
