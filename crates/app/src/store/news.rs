//! What the core says, in the words of the window. Each word has one place that hears it: [`News`] is for the window
//! (`App::hear`), a [`Change`] for the store (`Store::apply`), and what is [`Said`] for the conversation on screen
//! (`Conversation::hear`).

use super::{Conversation, Message, Request, Which};
use crate::{app::Shown, export::Export, facts::Fact, panel, pictures::Picture, sending};
use api::{
    AccountId, Json, MessageId, MochiId, Problem, ProjectId, ThreadId,
    accounts::{Account, Login},
    activity::ActivityChanged,
    asides::AsideAnswered,
    composer::{Key, Queued, Record},
    core::CoreInfo,
    installs::InstallState,
    keybindings::Keybindings,
    mcp::SignIn,
    messages::{self, Attachment, Part},
    mochis::Snapshot,
    permissions::Permission,
    projects::{Browsed, Category, Project},
    providers::{Model, Provider},
    pulls::{Badge, LinkedPullRequest},
    questions::Question,
    search::Found,
    settings::Settings,
    steps::{Stepped, Work},
    team::Team,
    terminals::Terminal,
    threads::{BackgroundChanged, CommandsChanged, ProgressChanged, Thread},
    turns::Turn,
};
use client::Told;
use serde::de::DeserializeOwned;

/// Something that the window does something about.
pub enum News {
    /// Only the store has to know.
    Store(Change),
    /// Only the conversation has to, when it is on screen.
    Said(ThreadId, Said),
    /// The core is there, and says what it is.
    Connected(Box<CoreInfo>),
    Projects(Vec<Project>),
    Project(Project),
    /// The one a person just added.
    Begun(Project),
    /// The category that was made for a project.
    Sorted(ProjectId, String),
    /// An account a person just added, which has to sign in.
    Joined(Account),
    /// An answer that a page shows, and that it has to ask for it again.
    Learned(Fact),
    Stale,
    /// Where the sign-in of an MCP server stands, after what the person just did about it here.
    Sign(SignIn),
    /// One of the mochis is no longer as it was.
    MochisChanged,
    /// A person made this one.
    Made(MochiId),
    /// The conversation of one, found or made again.
    Met(ThreadId),
    /// The conversation this window created, with the prompt that begins it.
    Created(Box<Thread>, Option<Queued>),
    /// A prompt the core did not take: it goes back where it was typed.
    NotSent(Shown, Queued, String),
    /// The same, for one that was taken back and did not leave again.
    NotSentAgain(ThreadId, String, Vec<Attachment>, String),
    /// The core took what was chosen for a conversation, or says why not.
    Chosen(ThreadId, Option<String>),
    Opened(Box<Conversation>),
    Older(ThreadId, Vec<Message>, Option<MessageId>),
    Turn(Box<Turn>),
    /// Someone took back what was said, or gave it back, maybe from another device.
    Turned(ThreadId),
    /// The person took back a prompt, which is written again, and all that followed it.
    TakenBack(Box<Conversation>, String, Vec<Attachment>),
    /// The same, for a prompt that is sent again as it was.
    Again(Box<Conversation>, String, Vec<Attachment>),
    /// The team of a conversation changed, and who is in it.
    Stirred(ThreadId),
    Team(ThreadId, Box<Team>),
    ThreadGone(ThreadId),
    /// A conversation that is read to be exported, and the message before which it goes on, until there is none.
    Exported(Box<Export>, Option<MessageId>),
    /// What is written and not sent in some conversations, and the last of them when there are others.
    Unsent(Vec<Record>, Option<Key>),
    /// About what is written and not sent.
    Box(Box<sending::Heard>),
    /// The answer to a question beside the turn.
    Aside(AsideAnswered),
    /// The shells of a conversation that run.
    Shells(ThreadId, Vec<Terminal>),
    /// What a surface of the panel asked for, and what the core says to one that listens.
    Panel(panel::Heard),
    Told(Told),
    /// A picture, or nothing when there is none to show, and the one that a mochi wears.
    Picture(Picture, Option<egui::ColorImage>),
    Portrait(String, Option<egui::ColorImage>),
    /// The folders in one of the machine.
    Browsed(Browsed),
    /// The messages that say what was looked for.
    Found(Found),
    Refused(String),
    /// An answer that says nothing the events do not.
    Done,
}

/// Something that the store knows is no longer as it was.
pub enum Change {
    /// The core went away.
    Lost,
    Projects(Vec<Project>),
    Categories(Vec<Category>),
    Project(Project),
    ProjectGone(ProjectId),
    Accounts(Vec<Account>),
    Account(Account),
    AccountGone(AccountId),
    Login(Login),
    Providers(Vec<Provider>),
    /// The models an agent has now.
    Models(String, Vec<Model>),
    /// How far the release of an agent is.
    Installing(String, InstallState),
    Settings(Box<Settings>),
    /// The keys the person chose for the commands of the window.
    Keys(Keybindings),
    /// Where the sign-in of an MCP server stands.
    Sign(SignIn),
    Mochis(Box<Snapshot>),
    Threads(Vec<Thread>),
    /// Those of a project, with what was put away.
    PutAway(Vec<Thread>),
    Thread(Box<Thread>),
    ThreadGone(ThreadId),
    Progress(ProgressChanged),
    /// Every permission, then every question, that waits in any conversation.
    Permissions(Vec<Permission>),
    Questions(Vec<Question>),
    Asked(Request),
    Answered(Which),
    /// The pull request of a conversation, if it has one.
    Pull(ThreadId, Option<Badge>),
    /// What the turn of each of these conversations did so far, then each step as it begins and ends.
    Steps(Vec<Work>),
    Stepped(Stepped),
}

/// Something of one conversation, which only matters while it is on screen.
pub enum Said {
    /// The page before the first one, and where the one before that ends.
    Older(Vec<Message>, Option<MessageId>),
    Message(Box<messages::Message>),
    Delta(messages::Delta),
    Part(MessageId, usize, Box<Part>),
    Ended(messages::Completed),
    Turn(Box<Turn>),
    Commands(CommandsChanged),
    /// What its agent set itself to do, and what it left running.
    Activity(ActivityChanged),
    Background(BackgroundChanged),
    /// The pull requests it is about.
    Pulls(Vec<LinkedPullRequest>),
    /// Who works for it, then what each of them did.
    Team(Box<Team>),
    Worked(Vec<Work>),
}

impl From<Change> for News {
    fn from(change: Change) -> Self {
        Self::Store(change)
    }
}

impl News {
    /// What comes of an answer that is a record, which this build may be unable to read.
    pub fn read<T: DeserializeOwned, N: Into<Self>>(
        answer: Result<Json<T>, Problem>,
        news: impl FnOnce(T) -> N,
    ) -> Self {
        let record = answer.map_err(|problem| problem.message);
        match record.and_then(|record| record.read().map_err(|error| error.to_string())) {
            Ok(record) => news(record).into(),
            Err(reason) => Self::Refused(reason),
        }
    }

    /// What comes of an answer, or why there is none.
    pub fn or_refused<T>(answer: Result<T, Problem>, news: impl FnOnce(T) -> Self) -> Self {
        answer.map_or_else(|problem| Self::Refused(problem.message), news)
    }
}

impl Change {
    pub fn models(agent: String, models: &Json<Vec<Model>>) -> Option<Self> {
        Some(Self::Models(agent, models.read().ok()?))
    }
}
