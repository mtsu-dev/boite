//! What the window knows of the core: a copy that each piece of news changes, and nothing else does.

mod events;
mod news;
mod open;

pub use news::News;
pub use open::{Conversation, Doing, Message};

use crate::{
    choices,
    chords::Chords,
    facts::{Fact, Facts},
    mochis::{self, Mochi},
    order::spoken,
    terminal::Shells,
};
use api::{
    Json, ProjectId, QuestionId, RequestId, ThreadId, Time,
    accounts::{Account, AccountStatus, Login},
    composer::Choice,
    keybindings,
    mcp::SignIn,
    messages::{self, Part},
    permissions::Permission,
    projects::Project,
    providers::Provider,
    pulls::Badge,
    questions::Question,
    settings::ModelFavorite,
    steps::{Step, Work},
    threads::{Thread, ThreadStatus},
    windows::{Ask, PATIENCE},
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

#[derive(Default)]
pub struct Store {
    pub connected: bool,
    /// What the core is on, by its name.
    pub machine: String,
    /// The projects were heard: that there is none means it.
    pub listed: bool,
    pub projects: Vec<Project>,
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
    pub threads: Vec<Thread>,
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

/// What an agent waits for a person to answer.
#[derive(Clone, Debug)]
pub enum Request {
    Permission(Permission),
    Question(Box<Question>),
    /// To look at a window, in this conversation.
    Window(ThreadId, Box<Ask>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    Permission(RequestId),
    Question(QuestionId),
    Window(RequestId),
}

impl Request {
    pub fn which(&self) -> Which {
        match self {
            Self::Permission(asked) => Which::Permission(asked.id),
            Self::Question(asked) => Which::Question(asked.id),
            Self::Window(_, asked) => Which::Window(asked.request_id),
        }
    }

    pub fn thread(&self) -> ThreadId {
        match self {
            Self::Permission(asked) => asked.thread_id,
            Self::Question(asked) => asked.thread_id,
            Self::Window(thread, _) => *thread,
        }
    }

    pub fn question(&self) -> Option<&Question> {
        match self {
            Self::Permission(_) | Self::Window(..) => None,
            Self::Question(asked) => Some(asked),
        }
    }

    pub fn since(&self) -> Time {
        match self {
            Self::Permission(asked) => asked.created_at,
            Self::Question(asked) => asked.created_at,
            Self::Window(_, asked) => Time(asked.expires_at.0 - PATIENCE.as_millis() as i64),
        }
    }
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
    pub fn apply(&mut self, news: News) {
        match news {
            News::Connected(machine) => {
                (self.connected, self.machine, self.problem) = (true, machine, None);
                self.pulls.clear();
                self.steps.clear();
                self.asked.clear();
            }
            News::Lost => self.connected = false,
            News::Keys(chosen) => {
                self.chords = Chords::of(Some(&chosen));
                self.facts.keep(Fact::of::<keybindings::Get>(Ok(chosen)));
            }
            News::Projects(projects) => (self.projects, self.listed) = (projects, true),
            News::Project(project) | News::Begun(project) => put(&mut self.projects, project, |project| project.id),
            News::ProjectGone(id) => self.projects.retain(|project| project.id != id),
            News::Accounts(accounts) => self.accounts = accounts,
            News::Account(account) => put(&mut self.accounts, account, |account| account.id),
            News::Providers(providers) => self.providers = providers,
            News::Models(agent, models) => {
                if let Some(known) = self.providers.iter_mut().find(|known| known.id == agent) {
                    known.models = models;
                }
            }
            News::Settings(settings) => {
                if let Ok(Value::Object(all)) = serde_json::to_value(&settings) {
                    self.settings.extend(all);
                }
                self.favorites = settings.model_favorites.items.0;
            }
            News::Learned(fact) => return self.facts.keep(fact),
            News::Joined(account) => put(&mut self.accounts, account, |account| account.id),
            News::AccountGone(id) => self.accounts.retain(|account| account.id != id),
            News::Login(login) => return put(&mut self.logins, login, |login| login.account_id),
            News::Sign(sign, _) => return put(&mut self.signs, sign, |sign| sign.id.clone()),
            News::Installing(agent, state) => {
                let known = self.providers.iter_mut().find(|known| known.id == agent);
                known.into_iter().for_each(|known| known.install = Some(state.clone()));
                return;
            }
            News::Mochis(known) => {
                self.mochis = mochis::of(&known);
                self.facts.keep(Fact::of::<api::mochis::Get>(Ok(*known)));
            }
            News::Threads(threads) => self.threads = threads,
            News::PutAway(threads) => {
                let known: HashSet<_> = threads.iter().map(|thread| thread.id).collect();
                self.threads.retain(|thread| !known.contains(&thread.id));
                self.threads.extend(threads);
            }
            News::Thread(mut thread) | News::Created(mut thread, _) => {
                if let Some((_, choice)) = self.choosing.get(&thread.id) {
                    choices::put(&mut thread, choice.clone());
                }
                if !matches!(thread.status, ThreadStatus::Running | ThreadStatus::Queued | ThreadStatus::Waiting) {
                    self.steps.remove(&thread.id).and_then(|_| self.pulls.remove(&thread.id));
                }
                // Answered elsewhere, while it was not on screen.
                if thread.status != ThreadStatus::Waiting
                    && self.open.as_ref().is_none_or(|open| open.thread != thread.id)
                {
                    self.requests.retain(|asked| !matches!(asked, Request::Window(of, _) if *of == thread.id));
                }
                put(&mut self.threads, *thread, |thread| thread.id);
            }
            News::ThreadGone(id) => {
                self.threads.retain(|thread| thread.id != id);
                self.open.take_if(|open| open.thread == id);
            }
            News::Progress(changed) => {
                if let Some(thread) = self.threads.iter_mut().find(|thread| thread.id == changed.thread_id) {
                    thread.progress = Some(changed.progress);
                }
            }
            News::Opened(conversation) | News::TakenBack(conversation, ..) | News::Again(conversation, ..) => {
                self.open = Some(*conversation);
                self.looks();
            }
            News::Permissions(all) => {
                self.requests.retain(|asked| !matches!(asked, Request::Permission(_)));
                self.requests.extend(all.into_iter().map(Request::Permission));
            }
            News::Questions(all) => {
                self.requests.retain(|asked| !matches!(asked, Request::Question(_)));
                self.requests.extend(all.into_iter().map(|asked| Request::Question(Box::new(asked))));
            }
            News::Asked(asked) => put(&mut self.requests, asked, Request::which),
            News::Answered(which) => self.requests.retain(|asked| asked.which() != which),
            News::Pull(thread, badge) => drop(self.pulls.insert(thread, badge)),
            News::Steps(turns) => {
                for Work { thread_id, mut steps, .. } in turns {
                    // Those that came as events since it was asked are newer.
                    let known = self.steps.entry(thread_id).or_default();
                    known.drain(..).for_each(|step| put(&mut steps, step, |step| (step.message_id, step.part_index)));
                    *known = steps;
                }
                return;
            }
            News::Stepped(stepped) => {
                if let Some(steps) = self.steps.get_mut(&stepped.thread_id) {
                    put(steps, stepped.step, |step| (step.message_id, step.part_index));
                }
                self.open.iter_mut().for_each(|open| open.apply(News::Stepped(stepped)));
                return;
            }
            News::Chosen(id, problem) => {
                self.choosing.retain(|thread, (left, _)| {
                    *left -= usize::from(*thread == id);
                    *left > 0
                });
                self.problem = problem.or(self.problem.take());
            }
            News::NotSent(_, _, reason) | News::Refused(reason) => self.problem = Some(reason),
            // What a panel or a picture shows is kept there.
            News::Browsed(_)
            | News::Found(_)
            | News::Box(_)
            | News::Aside(_)
            | News::MochisChanged
            | News::Stale
            | News::Met(_)
            | News::Made(_)
            | News::Turned(_)
            | News::Stirred(_)
            | News::Panel(_)
            | News::Told(_)
            | News::Picture(..)
            | News::Portrait(..)
            | News::Shells(..)
            | News::Done => return,
            News::Older(..)
            | News::Message(_)
            | News::Delta(_)
            | News::Part(..)
            | News::MessageEnded(_)
            | News::Commands(_)
            | News::Activity(_)
            | News::Background(_)
            | News::Pulls(..)
            | News::Team(..)
            | News::Worked(..)
            | News::Turn(_) => {
                let reads = matches!(news, News::Message(_) | News::Part(..));
                if let Some(open) = &mut self.open {
                    open.apply(news);
                }
                let before = self.requests.len();
                if reads {
                    self.looks();
                }
                if self.requests.len() == before {
                    return;
                }
            }
        }
        self.requests.sort_by_key(|asked| Reverse(asked.since()));
        let requests = &self.requests;
        self.open.iter_mut().for_each(|open| open.waits = requests.iter().any(|asked| asked.thread() == open.thread));
        self.version += 1;
    }

    /// Reads in the conversation on screen which windows its agent waits to look at: only its messages say so.
    fn looks(&mut self) {
        let Some(open) = &self.open else { return };
        self.requests.retain(|asked| !matches!(asked, Request::Window(thread, _) if *thread == open.thread));
        let parts = open.messages.iter().flat_map(|message| &message.parts);
        self.requests.extend(parts.filter_map(|part| match part {
            Part::WindowConsent(ask) if ask.answer.is_none() => {
                Some(Request::Window(open.thread, Box::new(ask.clone())))
            }
            _ => None,
        }));
    }

    /// What waits in a conversation or for one of its subagents, the first that was asked.
    pub fn request(&self, thread: ThreadId) -> Option<&Request> {
        self.requests.iter().rfind(|asked| self.root(asked.thread()) == thread)
    }

    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    pub fn thread(&self, id: ThreadId) -> Option<&Thread> {
        self.threads.iter().find(|thread| thread.id == id)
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

/// Replaces the one with the same id, or adds it.
fn put<T, I: PartialEq>(list: &mut Vec<T>, item: T, id: impl Fn(&T) -> I) {
    match list.iter_mut().find(|known| id(known) == id(&item)) {
        Some(known) => *known = item,
        None => list.push(item),
    }
}
