//! What the core says, in the words of the window.

use super::{Conversation, Message, Request, Which, readable};
use crate::{
    app::Shown,
    facts::Fact,
    pictures::Picture,
    sending::{Heard, elsewhere},
};
use api::{
    AccountId, Event, Json, MessageId, MochiId, Problem, ProjectId, ThreadId,
    accounts::{self, Account, Login},
    activity, asides,
    branches::{Restored, Truncated},
    composer::Queued,
    installs::{self, InstallState},
    keybindings::Keybindings,
    mcp::SignIn,
    messages::{self, Attachment, Part},
    mochis::Snapshot,
    permissions::{self, Permission},
    projects::{self, Project},
    providers::{self, Model, Provider},
    pulls::{self, Badge, LinkedPullRequest},
    questions::{self, Question},
    settings::{self, Settings},
    steps::{Stepped, Work},
    team,
    terminals::Terminal,
    threads::{self, Thread},
    turns::{self, Turn},
    update,
};
use client::Told;
use serde::de::DeserializeOwned;

/// Something the core said.
pub enum News {
    /// The name of the machine the core is on.
    Connected(String),
    Lost,
    Projects(Vec<Project>),
    Project(Project),
    ProjectGone(ProjectId),
    /// The one a person just added.
    Begun(Project),
    /// The messages that say what was looked for.
    Found(api::search::Found),
    /// The folders in one of the machine.
    Browsed(projects::Browsed),
    Accounts(Vec<Account>),
    Account(Account),
    Providers(Vec<Provider>),
    /// The models an agent has now.
    Models(String, Vec<Model>),
    Settings(Box<Settings>),
    /// An answer that a page shows, and that it has to ask for it again.
    Learned(Fact),
    Stale,
    /// An account a person just added, which has to sign in.
    Joined(Account),
    AccountGone(AccountId),
    Login(Login),
    /// Where the sign-in of an MCP server stands, and whether the person just did something about it here.
    Sign(SignIn, bool),
    /// How far the release of an agent is.
    Installing(String, InstallState),
    Mochis(Box<Snapshot>),
    /// One of them is no longer as it was.
    MochisChanged,
    /// A person made this one.
    Made(MochiId),
    /// The conversation of one, found or made again.
    Met(ThreadId),
    Threads(Vec<Thread>),
    /// The shells of a conversation that run.
    Shells(ThreadId, Vec<Terminal>),
    /// Those of a project, with what was put away.
    PutAway(Vec<Thread>),
    Thread(Box<Thread>),
    ThreadGone(ThreadId),
    Progress(threads::ProgressChanged),
    /// The conversation this window created, with the prompt that begins it.
    Created(Box<Thread>, Option<Queued>),
    Opened(Box<Conversation>),
    Older(ThreadId, Vec<Message>, Option<MessageId>),
    Message(Box<messages::Message>),
    Delta(messages::Delta),
    Part(ThreadId, MessageId, usize, Box<Part>),
    /// Someone took back what was said, or gave it back, maybe from another device.
    Turned(ThreadId),
    MessageEnded(messages::Completed),
    Turn(Box<Turn>),
    /// Every permission, then every question, that waits in any conversation.
    Permissions(Vec<Permission>),
    Questions(Vec<Question>),
    Asked(Request),
    Answered(Which),
    /// The person took back a prompt, which is written again, and all that followed it.
    TakenBack(Box<Conversation>, String, Vec<Attachment>),
    /// The same, for a prompt that is sent again as it was.
    Again(Box<Conversation>, String, Vec<Attachment>),
    /// The pull request of a conversation, if it has one.
    Pull(ThreadId, Option<Badge>),
    /// Those the conversation on screen is about.
    Pulls(ThreadId, Vec<LinkedPullRequest>),
    /// The team of a conversation changed: who is in it, then what each of them did.
    Stirred(ThreadId),
    Team(ThreadId, Box<team::Team>),
    Worked(ThreadId, Vec<Work>),
    /// What the turn of each of these conversations did so far, then each step as it begins and ends.
    Steps(Vec<Work>),
    Stepped(Stepped),
    /// What a surface of the panel asked for, and what the core says to one that listens.
    Panel(crate::panel::Heard),
    Told(Told),
    /// A picture, or nothing when there is none to show.
    Picture(Picture, Option<egui::ColorImage>),
    /// The one that a mochi wears.
    Portrait(String, Option<egui::ColorImage>),
    /// A prompt the core did not take: it goes back where it was typed.
    NotSent(Shown, Queued, String),
    /// About what is written and not sent.
    Box(Box<Heard>),
    Commands(threads::CommandsChanged),
    /// The keys the person chose for the commands of the window.
    Keys(Keybindings),
    /// The answer to a question beside the turn.
    Aside(asides::AsideAnswered),
    /// What the agent of a conversation set itself to do, and what it left running.
    Activity(activity::ActivityChanged),
    Background(threads::BackgroundChanged),
    /// The core took what was chosen for a conversation, or says why not.
    Chosen(ThreadId, Option<String>),
    Refused(String),
    /// An answer that says nothing the events do not.
    Done,
}

fn read<E: Event + DeserializeOwned>(told: &Told) -> Option<E> {
    told.is::<E>().then(|| told.read().ok()).flatten()
}

impl News {
    /// What an event says, or nothing when this window shows nothing of it.
    pub fn hear(told: &Told) -> Option<Self> {
        if let Some(delta) = read::<messages::Delta>(told) {
            return Some(Self::Delta(delta));
        }
        if let Some(changed) = read::<messages::PartChanged>(told) {
            let part = Box::new(changed.part.read().ok()?);
            return Some(Self::Part(changed.thread_id, changed.message_id, changed.part_index, part));
        }
        read(told)
            .map(|threads::Updated(row)| row)
            .or_else(|| read(told).map(|threads::Created(row)| row))
            .and_then(|row| Some(Self::Thread(Box::new(row.read().ok()?))))
            .or_else(|| read(told).map(|gone: threads::Removed| Self::ThreadGone(gone.thread_id)))
            .or_else(|| read(told).map(Self::Progress))
            .or_else(|| read(told).map(Self::Commands))
            .or_else(|| read(told).map(Self::Aside))
            .or_else(|| read(told).map(Self::Activity))
            .or_else(|| read(told).map(Self::Background))
            .or_else(|| read(told).map(elsewhere))
            .or_else(|| read(told).map(|settings::Updated(settings)| Self::settings(settings)))
            .or_else(|| {
                read(told).and_then(|probed: providers::Probed| Self::models(probed.provider_id, &probed.models))
            })
            .or_else(|| read(told).map(|messages::Started(message)| Self::Message(Box::new(message))))
            .or_else(|| read(told).map(Self::MessageEnded))
            .or_else(|| read(told).map(|turns::Started(turn)| Self::Turn(turn.into())))
            .or_else(|| read(told).map(|turns::Finished(turn)| Self::Turn(turn.into())))
            .or_else(|| read(told).map(|questions::Asked(asked)| Self::Asked(Request::Question(Box::new(asked)))))
            .or_else(|| read(told).map(|done: questions::Answered| Self::Answered(Which::Question(done.question_id))))
            .or_else(|| read(told).map(|permissions::Requested(asked)| Self::Asked(Request::Permission(asked))))
            .or_else(|| {
                read(told).map(|done: permissions::Resolved| Self::Answered(Which::Permission(done.request_id)))
            })
            .or_else(|| read(told).map(Self::Stepped))
            .or_else(|| read(told).map(|Truncated(at)| Self::Turned(at.thread_id)))
            .or_else(|| read(told).map(|Restored(at)| Self::Turned(at.thread_id)))
            .or_else(|| read(told).map(|changed: team::Changed| Self::Stirred(changed.thread_id)))
            .or_else(|| read(told).map(|links: pulls::LinksChanged| Self::Pulls(links.thread_id, links.pull_requests)))
            .or_else(|| read(told).map(|_: api::mochis::Changed| Self::MochisChanged))
            .or_else(|| read(told).map(|projects::Added(project)| Self::Project(project)))
            .or_else(|| read(told).map(|projects::Updated(project)| Self::Project(project)))
            .or_else(|| read(told).map(|gone: projects::Removed| Self::ProjectGone(gone.project_id)))
            .or_else(|| read(told).map(|accounts::Updated(account)| Self::Account(account)))
            .or_else(|| Self::of_pages(told))
    }

    /// What only the settings and the foot of the list show.
    fn of_pages(told: &Told) -> Option<Self> {
        let stale = [
            installs::UpdatesChanged::NAME,
            api::mcp::Changed::NAME,
            api::brain::Config::NAME,
            api::group::Updated::NAME,
            api::group::Presence::NAME,
        ];
        if stale.iter().any(|name| told.name == *name) {
            return Some(Self::Stale);
        }
        read(told)
            .map(|accounts::QuotasUpdated(quotas)| Self::Learned(Fact::of::<accounts::Quotas>(Ok(quotas))))
            .or_else(|| read(told).map(|update::Changed(status)| Self::Learned(Fact::of::<update::Get>(Ok(status)))))
            .or_else(|| read(told).map(Self::Keys))
            .or_else(|| read(told).map(Self::Login))
            .or_else(|| read(told).map(|gone: accounts::Removed| Self::AccountGone(gone.account_id)))
            .or_else(|| read(told).map(|on: installs::Progress| Self::Installing(on.provider_id, on.state)))
            .or_else(|| read(told).map(|providers::Updated(all)| Self::Providers(readable(&all.loaded))))
    }

    pub fn settings(settings: Settings) -> Self {
        Self::Settings(Box::new(settings))
    }

    pub fn models(agent: String, models: &Json<Vec<Model>>) -> Option<Self> {
        Some(Self::Models(agent, models.read().ok()?))
    }

    /// The same for an answer that is a record, which this build may be unable to read.
    pub fn read<T: DeserializeOwned>(answer: Result<Json<T>, Problem>, news: impl FnOnce(T) -> Self) -> Self {
        let record = answer.map_err(|problem| problem.message);
        match record.and_then(|record| record.read().map_err(|error| error.to_string())) {
            Ok(record) => news(record),
            Err(reason) => Self::Refused(reason),
        }
    }

    /// The answer as news, or why there is none.
    pub fn or_refused<T>(answer: Result<T, Problem>, news: impl FnOnce(T) -> Self) -> Self {
        answer.map_or_else(|problem| Self::Refused(problem.message), news)
    }
}
