//! What the core says, in the words of the window.

use super::{Conversation, Message, Request, Which};
use crate::{app::Shown, facts::Fact, pictures::Picture, sending::Heard};
use api::{
    AccountId, Json, MessageId, MochiId, Problem, ProjectId, ThreadId,
    accounts::{Account, Login},
    activity, asides,
    composer::Queued,
    installs::InstallState,
    keybindings::Keybindings,
    mcp::SignIn,
    messages::{self, Attachment, Part},
    mochis::Snapshot,
    permissions::Permission,
    projects::{self, Project},
    providers::{Model, Provider},
    pulls::{Badge, LinkedPullRequest},
    questions::Question,
    settings::Settings,
    steps::{Stepped, Work},
    team,
    terminals::Terminal,
    threads::{self, Thread},
    turns::Turn,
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

impl News {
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
