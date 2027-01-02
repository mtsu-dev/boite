//! What the core says, in the words of the window. Each word has one place that hears it: [`News`] is for the window
//! (`App::hear`), a [`Change`] for the store (`Store::apply`), and what is [`Said`] for the conversation on screen
//! (`Conversation::hear`).

use super::{Conversation, Older, Request, Which};
use crate::{
    app::{Order, Shown, Step},
    back::Prompt,
    composer::cold,
    conversation::NotOpened,
    desk::away::Away,
    drafts,
    export::Export,
    facts::{Fact, Mark},
    imports,
    kept::{ahead, copy::Copy},
    link, logo,
    mochis::{What, moves},
    notices, panel,
    pictures::{Came, Picture, kept::Stored},
    presence, search, secret, sending, shown,
    theme::Own,
    voice, web,
};
use api::{
    AccountId, Json, MailboxId, MessageId, MochiId, Problem, ProjectId, QuestionId, ThreadId,
    accounts::{Account, Login},
    activity::{ActivityChanged, ActivityKind, Suggestion},
    asides::AsideAnswered,
    composer::{Key, Queued, Record},
    core::Welcome,
    incidents::Incident,
    installs::InstallState,
    keybindings::Keybindings,
    logs::Line,
    mcp::SignIn,
    messages::{self, Attachment, Part, Prompt as Start},
    mochis::Snapshot,
    moves::Target,
    panel_apps::Summary,
    permissions::Permission,
    projects::{Browsed, Category, Project},
    providers::{Model, Provider},
    pulls::{Badge, LinkedPullRequest},
    questions::Question,
    screens::Screen,
    settings::Settings,
    steps::{Stepped, Work},
    team::Team,
    terminals::Terminal,
    threads::{BackgroundChanged, CommandsChanged, CreateParams, LoadChanged, ProgressChanged, Thread},
    trace::MemoryEvent,
    turns::{self, Turn},
    usage::Past,
    workflows::Run,
};
use client::Told;
use serde::de::DeserializeOwned;
use std::path::PathBuf;

/// Something that the window does something about.
pub enum News {
    /// Only the store has to know.
    Store(Change),
    /// The apps that agents keep in the panel of this conversation.
    /// Nothing once the core refused: nobody asked for them.
    Apps(ThreadId, Option<Vec<Summary>>),
    /// Of the contacts.
    People(crate::people::Heard),
    /// What was asked was done, and this comes after it.
    Then(Box<Order>),
    /// A goal or a loop is removed, or why it is not.
    Left(ThreadId, ActivityKind, Option<Problem>),
    /// What is left of the accounts, as they answer.
    Limits(crate::limits::reads::Heard),
    /// How far the next Boite is.
    Update(crate::desk::update::Heard),
    /// The conclusions of a conversation left for the one it began in, or why they did not.
    Returned(ThreadId, Option<Problem>),
    /// Where a person signs in for a mochi to read this mailbox, unless they are already.
    Mailbox(MailboxId, Option<String>),
    /// The core wrote down that something failed.
    Wrong(Box<Line>),
    /// Only the conversation has to, when it is on screen.
    Said(ThreadId, Said),
    /// The core is there, and says what it is.
    Connected(Box<Welcome>),
    Projects(Vec<Project>),
    Project(Project),
    /// The one a person just added.
    Begun(Project),
    /// The category that was made for a project.
    Sorted(ProjectId, String),
    /// An account a person just added, which has to sign in.
    Joined(Account),
    /// The sign-in of the account that was just made for it could not start, and why.
    NotJoined(AccountId, String),
    /// The files of an agent that is being repaired are gone, or not all of them.
    Cleared(String, InstallState),
    /// Whether the core took what a person wrote, and what else comes of it.
    Handed(Mark, bool, Box<News>),
    /// An answer that a page shows, and that it has to ask for it again.
    Learned(Fact),
    Stale,
    /// Which machines there are changed, or what is known of one.
    Group,
    Today(Box<Result<Past, String>>),
    /// Where the sign-in of an MCP server stands, after what the person just did about it here.
    Sign(SignIn),
    /// One of the mochis is no longer as it was.
    MochisChanged,
    /// A person made this one.
    Made(MochiId),
    /// The conversation of one, found or made again, and what of it covers that.
    Met(ThreadId, Option<What>),
    /// About a mochi that goes to another machine.
    Goes(Box<moves::Heard>),
    /// The machines a conversation can go to, or why they are not known.
    Targets(ThreadId, Result<Vec<Target>, String>),
    /// What the person wanted in their clipboard.
    Copy(String),
    /// The conversation this window created, with the prompt that begins it.
    Created(Box<Thread>, Option<(Shown, Queued)>),
    /// The folders of the conversations of no project are there: one can begin, with its prompt.
    Apart(Project, Shown, Queued),
    /// The connection was lost before the core said that it made this conversation, or was asked for it.
    Cut(Shown, Box<Queued>, Option<Box<CreateParams>>),
    /// A prompt the core did not take: it goes back where it was typed.
    NotSent(Shown, Queued, String),
    /// What becomes of a message for a conversation that its provider forgot.
    Cold(ThreadId, cold::Said),
    /// The same, for one that was taken back and did not leave again.
    NotSentAgain(ThreadId, Prompt, Vec<Attachment>, String),
    /// The core took what was written there as an answer, by the id it left with.
    Answered(Shown, String),
    /// The core did not take the answer to this question: its words go back where they were written.
    NotAnswered(QuestionId, Option<(Shown, Queued)>, String),
    /// The core took what was chosen for a conversation, or says why not.
    Chosen(ThreadId, Option<String>),
    Opened(Box<Conversation>),
    /// The same as it was when the machine last said it, until that says it again.
    Stood(Box<Conversation>),
    /// What the window before this one had in its boxes, and the core has yet to hear of, with the file that has it. Then
    /// what the core had of them the last time.
    Held(PathBuf, Vec<drafts::Held>, Vec<Record>),
    /// What was said before this message, and before which there is more. Or why it did not come.
    Older(ThreadId, MessageId, Result<Older, Option<String>>),
    Turn(Box<Turn>),
    /// Someone took back what was said, or gave it back, maybe from another device.
    Turned(ThreadId),
    /// The person took back a prompt, which is written again, and all that followed it.
    TakenBack(Box<Conversation>, Prompt, Vec<Attachment>),
    /// The same, for a prompt that is sent again as it was.
    Again(Box<Conversation>, Prompt, Vec<Attachment>),
    /// A prompt was taken out for this one, which goes in its place, or was not.
    Replaced(ThreadId, MessageId, Box<Queued>, Result<Box<Conversation>, (bool, String)>),
    /// The team of a conversation changed, and who is in it.
    Stirred(ThreadId),
    Team(ThreadId, Box<Team>),
    /// A conversation is gone, and whether that is for good.
    ThreadGone(ThreadId, bool),
    /// A conversation could not be read, and why.
    NotOpened(ThreadId, NotOpened),
    /// A machine beside the one in front has it.
    Elsewhere(ThreadId),
    /// A conversation that is read to be exported, and the message before which it goes on, until there is none.
    Exported(Box<Export>, Option<MessageId>),
    /// What is written and not sent in some conversations, and the last of them when there are others.
    Unsent(Vec<Record>, Option<Key>),
    /// About what is written and not sent.
    Box(Box<sending::Heard>),
    /// About a key that an agent asked for, or that a person lent.
    Secret(secret::Heard),
    /// About what a person is told of while they look elsewhere.
    Notice(notices::Heard),
    /// Something was stopped or held back for want of memory.
    Memory(Box<MemoryEvent>),
    /// The answer to a question beside the turn.
    Aside(AsideAnswered),
    /// About what a person says into their microphone.
    Voice(voice::Told),
    /// The microphones of this machine, by their names.
    Microphones(Vec<String>),
    /// The fonts that the person chose, found on this computer or not.
    Fonts(Own),
    Presence(presence::Heard),
    /// The core counted a crack of the Whip, or knows nothing of the conversation it was on.
    Whipped,
    Unwhipped,
    /// The shells of a conversation that run.
    Shells(ThreadId, Vec<Terminal>),
    /// What a surface of the panel asked for, and what the core says to one that listens.
    Panel(panel::Heard),
    /// A file that is being saved, which goes on without its surface.
    File(panel::Saving),
    Told(Told),
    /// A picture, or nothing when there is none to show, and the one that a mochi wears.
    Picture(Picture, Came),
    Kept(Stored, Option<egui::ColorImage>),
    /// One for the clipboard, nothing when it is in the downloads, or why it is in neither.
    Taken(Result<Option<egui::ColorImage>, String>),
    Portrait(String, Option<egui::ColorImage>),
    /// The one that a gateway gives to what it has: nothing when it did not come, or came and makes no picture.
    Logo(logo::Given, Option<Option<egui::ColorImage>>),
    /// The folders in one of the machine.
    Browsed(Browsed),
    /// For the dialog that brings in a conversation from outside.
    Imports(imports::Heard),
    /// The programs whose windows the agents of a project may see.
    Allowed(ProjectId, Result<api::windows::Allowed, String>),
    /// What the search asked for.
    Found(search::Heard),
    /// How far a path of a text was followed.
    Followed(ThreadId, Step),
    /// Where a browser reads a page that an answer has in its text.
    Page(String),
    /// What a page of the person's own browser did, by the name of its tab.
    Web(String, web::Event),
    /// Where the core serves a page that an agent published.
    Framed(ThreadId, shown::Which, Result<String, String>),
    /// How far a file is that a person wants, or why it did not come.
    Fetched(ThreadId, shown::Which, shown::Want, Result<shown::Step, String>),
    Refused(String),
    /// An answer that says nothing the events do not.
    Done,
    /// One that is for the link itself, or that came too late: the window sleeps on.
    Inside,
}

/// Something that the store knows is no longer as it was.
pub enum Change {
    /// The core went away.
    Lost,
    /// Why there is none, or why the one there says nothing. `Looking` when it does again.
    Away(Away),
    /// What it had the last time.
    Copy(Box<Copy>),
    /// Of the conversations that are kept before a person opens them.
    Ahead(ahead::Came),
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
    /// The incidents of a project, or none when the core would not say, and one that changed.
    Incidents(ProjectId, Option<Vec<Incident>>),
    Incident(Box<Incident>),
    Threads(Vec<Thread>),
    /// They could not be read.
    Unlisted,
    /// Those of a project, with what was put away.
    PutAway(Vec<Thread>),
    /// All of them, of every project.
    Archive(Vec<Thread>),
    Thread(Box<Thread>),
    ThreadGone(ThreadId),
    Progress(ProgressChanged),
    Load(LoadChanged),
    /// Every permission, then every question, that waits in any conversation.
    Permissions(Vec<Permission>),
    Questions(Vec<Question>),
    Asked(Request),
    Answered(Which),
    /// The pull request of a conversation, if it has one.
    Pull(ThreadId, Option<Badge>),
    /// The programs that the agent of this conversation has on a screen of its own.
    Screens(ThreadId, Vec<Screen>),
    /// What the turn of each of these conversations did so far, then each step as it begins and ends.
    Steps(Vec<Work>),
    Stepped(Stepped),
}

/// Something of one conversation, which only matters while it is on screen.
pub enum Said {
    /// The page before the first one, and where the one before that ends.
    Older(Older),
    /// The start of each prompt of all of it, when the core said it.
    Prompts(Option<Vec<Start>>),
    Message(Box<messages::Message>),
    Delta(messages::Delta),
    Part(MessageId, usize, Box<Part>),
    Ended(messages::Completed),
    Turn(Box<Turn>),
    /// What a turn runs on, or what its agent was told, is not what it began with.
    Switched(Box<turns::Switched>),
    Commands(CommandsChanged),
    /// What its agent set itself to do, and what it left running.
    Activity(ActivityChanged),
    Background(BackgroundChanged),
    /// Something of it was stopped or held back for want of memory.
    Memory(Box<MemoryEvent>),
    /// What it thinks the person says next.
    Suggested(Option<Suggestion>),
    /// The pull requests it is about.
    Pulls(Vec<LinkedPullRequest>),
    /// Who works for it.
    Team(Box<Team>),
    /// The workflows it started.
    Runs(Vec<Run>),
    /// Whether a person has to let it write to the others again.
    Cut(bool),
    /// Where one of its files stands on this machine.
    File(shown::Which, Option<shown::Held>),
    /// More is known of one of its films.
    Film(shown::Which),
    /// How one of its pages stands in its answer.
    Frame(shown::Which, shown::Frame),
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

    /// Has what came of an answer know when it was asked for.
    pub fn asked(self, since: Mark) -> Self {
        match self {
            Self::Learned(fact) => Self::Learned(fact.asked(since)),
            Self::Handed(mark, taken, news) => Self::Handed(mark, taken, Box::new(news.asked(since))),
            other => other,
        }
    }

    /// What comes of an answer that a person did not ask for: nothing when it was lost with the connection.
    pub fn unless_cut<T>(answer: Result<T, Problem>, news: impl FnOnce(Result<T, Problem>) -> Self) -> Self {
        if answer.as_ref().is_err_and(link::is_cut) { Self::Done } else { news(answer) }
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
