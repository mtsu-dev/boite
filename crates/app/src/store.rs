//! What the window knows of the core: a copy that each [`Change`] it says makes, and nothing else does.

mod changes;
mod events;
mod news;
mod open;
mod requests;
mod threads;

pub use news::{Change, News, Said};
pub use open::{Conversation, Doing, Message, Older, revision};
pub use requests::{Request, Which};
pub use threads::Threads;

use crate::{
    chords::Chords,
    desk::{away::Away, material::Material},
    drafts::Entry,
    facts::Facts,
    habits::{Control, Hidden},
    incidents::Register,
    kept::{Reading, ahead::Ahead, copy::Copied, talks::Talked},
    mochis::{Mochi, moves::Moves},
    order::spoken,
    panel::{Asides, Played, Typed},
    popover::Talls,
    presence::Presence,
    terminal::Shells,
    theme::Fonts,
    toasts::Problems,
};
use api::{
    Json, MailboxId, ProjectId, ThreadId,
    accounts::{Account, AccountStatus, Login},
    activity::ActivityKind,
    composer::{Choice, Queued},
    core::{CoreInfo, Endpoint, Overheard},
    group::Machine,
    mcp::SignIn,
    messages,
    moves::Target,
    panel_apps::Summary,
    projects::{Category, Project, ProjectKind},
    providers::Provider,
    pulls::Badge,
    secrets::{SecretHeld, SecretRequest},
    settings::ModelFavorite,
    steps::Step,
    threads::{PermissionMode, Thread},
    usage::Past,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::{
    collections::{HashMap, HashSet},
    mem,
};

/// Where a conversation can go, or why nobody knows.
pub type Targets = Result<Vec<Target>, String>;

#[derive(Default)]
pub struct Store {
    pub connected: bool,
    /// The contacts, while they are on.
    pub people: crate::people::People,
    /// The core takes this window for a paired device, which may do less than its owner.
    pub guest: bool,
    /// Who can read what is said to the core, once it said so.
    pub link: Option<Overheard>,
    /// Why it is not, or why the core it is connected to says nothing.
    pub away: Away,
    /// That the window broke the last time, to say once the core is there.
    pub broke: Option<String>,
    /// How far the next Boite is, when a package brought this one.
    pub update: Option<crate::desk::update::State>,
    /// When this window last had the machine look for what is newer by itself.
    pub looked: Option<api::Time>,
    /// An icon beside the clock brings the window back.
    pub tray: bool,
    /// What the group says of this machine, if there is one.
    pub known: Option<Machine>,
    /// What names the core, whatever machine it is on.
    pub core: String,
    /// The version of Boite that it is.
    pub boite: String,
    /// What the core is on, by its name.
    pub machine: String,
    pub os: String,
    /// It is not this computer, or this is a page: its paths are read there, and never here.
    pub afar: bool,
    /// What that core has and another may not, as it said when the window came to it.
    pub features: Map<String, Value>,
    /// How it follows the programs of an agent, in its words.
    pub tracking: Value,
    /// Where it answers.
    pub endpoint: Option<Endpoint>,
    /// All that it said of itself then.
    pub info: Option<CoreInfo>,
    /// The projects were heard: that there is none means it.
    pub listed: bool,
    pub projects: Vec<Project>,
    pub categories: Vec<Category>,
    pub accounts: Vec<Account>,
    pub providers: Vec<Provider>,
    /// The accounts, then the agents, then the conversations, were heard: that there is none means it.
    pub heard: [bool; 3],
    /// The conversations could not be read the last time they were asked for.
    pub unlisted: bool,
    /// The buttons that the person put away.
    pub hidden: Hidden,
    /// What the last conversation that began here may do without asking.
    pub mode: Option<PermissionMode>,
    pub reading: Reading,
    /// How the work goes is a button away, in the list and in the title bar.
    pub follows: bool,
    /// The agents whose models were asked for: those of the list are only what they are known for.
    pub asked: HashSet<String>,
    /// Those of them that answered: a model that is not in their list is gone.
    pub whole: HashSet<String>,
    /// The keys of its commands.
    pub chords: Chords,
    /// The project of what is on screen.
    pub here: Option<ProjectId>,
    /// The conversations in whose box something waits to be sent.
    pub unsent: HashSet<ThreadId>,
    /// What the person just sent from what is in view, until it shows there as what they said.
    pub going: Vec<Queued>,
    /// The conversations that are written and not sent, the newest first.
    pub drafts: Vec<Entry>,
    /// What this machine was told of the window last.
    pub introduced: String,
    /// The terminals that this window shows.
    pub shells: Shells,
    /// What is typed in the files and not saved.
    pub typed: Typed,
    /// What can be put behind the window, for its person to choose from.
    pub materials: &'static [Material],
    /// The canvas of designs is on.
    pub designs: bool,
    /// The conversations whose agent had a program on a screen of its own.
    pub played: Played,
    /// What is written elsewhere in the panel and not sent.
    pub aside: Asides,
    /// What is left of the model in use shows at the foot of the list.
    pub pinned: bool,
    /// How tall a person made what the foot of the list opens.
    pub talls: Talls,
    /// Whether the rope of the Whip is out. Nothing while there is no Whip.
    pub whip: Option<bool>,
    /// How many of its cracks the core counted since the window opened.
    pub cracks: u64,
    /// The settings by their names, and those of this window as `window`.
    pub settings: Map<String, Value>,
    /// How many turns ended since the window opened.
    pub turns: u64,
    /// The fonts of the computer.
    pub fonts: Fonts,
    /// What friends see of the work here.
    pub presence: Presence,
    /// What the page in view asked for.
    pub facts: Facts,
    /// How far the reading of the limits is.
    pub limits: crate::limits::reads::Reads,
    /// The programs whose windows the agents of each project may see.
    pub allowed: HashMap<ProjectId, Result<api::windows::Allowed, String>>,
    /// The sign-ins that run, and how the last ones ended.
    pub logins: Vec<Login>,
    /// Where the sign-in of each MCP server stands.
    pub signs: Vec<SignIn>,
    /// The models marked with a star, in their order.
    pub favorites: Vec<ModelFavorite>,
    pub mochis: Vec<Mochi>,
    pub moves: Moves,
    /// Those of the projects, while their page is open.
    pub incidents: Register,
    /// The apps that agents keep in the panel of the conversation on screen.
    pub apps: Vec<Summary>,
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
    /// What the window keeps of these lists, for when the machine is away.
    pub copied: Copied,
    pub talked: Talked,
    pub ahead: Ahead,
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
    /// What is of the window goes with the machine that is in front.
    pub fn trade(&mut self, other: &mut Self) {
        mem::swap(&mut self.whip, &mut other.whip);
        mem::swap(&mut self.fonts, &mut other.fonts);
        mem::swap(&mut self.broke, &mut other.broke);
        mem::swap(&mut self.tray, &mut other.tray);
        mem::swap(&mut self.hidden, &mut other.hidden);
        mem::swap(&mut self.pinned, &mut other.pinned);
        mem::swap(&mut self.talls, &mut other.talls);
        mem::swap(&mut self.mode, &mut other.mode);
        mem::swap(&mut self.reading, &mut other.reading);
        mem::swap(&mut self.follows, &mut other.follows);
        mem::swap(&mut self.designs, &mut other.designs);
        mem::swap(&mut self.problems, &mut other.problems);
        self.settings.extend(other.settings.remove_entry("window"));
    }

    /// Whether it is there and said which projects and conversations it has.
    pub const fn is_heard(&self) -> bool {
        self.connected && self.listed && self.heard[2]
    }

    /// Whether its projects and its conversations can be shown: what it says now, or said before it left. A project is
    /// not shown before, as one where nobody ever wrote.
    pub const fn is_told(&self) -> bool {
        self.listed && (self.heard[2] || self.unlisted || self.copied.at.is_some())
    }

    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    /// The project of the conversations that are about none, once there was one.
    pub fn apart(&self) -> Option<ProjectId> {
        self.projects.iter().find(|project| project.kind == Some(ProjectKind::Drafts)).map(|project| project.id)
    }

    /// Whether the core said its settings. Those of this window are there before: without the others, a switch would show
    /// what nobody chose, and a press on it would write that down.
    pub fn has_settings(&self) -> bool {
        self.settings.keys().any(|key| key != "window")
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

    /// Whether a conversation is this one, or works for it at any depth.
    pub fn is_under(&self, id: ThreadId, of: ThreadId) -> bool {
        let parent = |id: &ThreadId| self.thread(*id).and_then(|thread| thread.parent_thread_id);
        std::iter::successors(Some(id), parent).any(|id| id == of)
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

    /// Whether a model has a star, directly or through an alias without a separate effort.
    pub fn favorite(&self, provider: &str, model: &str) -> bool {
        let models = self.provider(provider).map_or(&[][..], |agent| &agent.models);
        self.favorites.iter().any(|star| {
            if star.provider_id.0 != provider {
                return false;
            }
            if star.model.id.0 == model {
                return true;
            }
            let Some((resolved, alias)) = api::providers::resolve(models, &star.model.id.0) else {
                return false;
            };
            let effort = alias.and_then(|alias| alias.effort.as_deref());
            let default = resolved.effort.as_ref().and_then(|effort| effort.default.as_deref());
            resolved.id == model && (effort.is_none() || effort == default)
        })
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
