//! What the agents of two people ask of each other, what that puts in touch, and what waits for their owners.

use crate::{
    ThreadId, Time,
    letters::{Correspondent, End, Letter, LetterStatus},
    none,
};
use serde::{Deserialize, Serialize};

/// How many decided requests, or flags, are shown.
pub const DECIDED: usize = 50;
/// How many letters wait for the owner in one list.
pub const HELD: usize = 50;
/// How many letters a page of [`TopicPage`] holds.
pub const LETTERS: usize = 40;

/// An agent wants to work with somebody else's: one of this machine asked, or that of a contact did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: String,
    pub direction: super::Direction,
    /// Empty until the mochi of the contacts chose who to ask, and `contact` too.
    pub core_id: String,
    /// What this owner calls the contact.
    pub contact: String,
    /// Nothing from a Boite that only knew [`Want::Share`].
    #[serde(default, skip_serializing_if = "none")]
    pub want: Option<Want>,
    /// The conversation it asked for by its address.
    #[serde(default, skip_serializing_if = "none")]
    pub target: Option<Target>,
    /// Who it waits for. Without it, the contact.
    #[serde(default, skip_serializing_if = "none")]
    pub stage: Option<Stage>,
    /// Whether the mochi may do what is asked without a word of the owner.
    #[serde(default, skip_serializing_if = "none")]
    pub approved: Option<bool>,
    /// What the mochi would do, once the owner says yes.
    #[serde(default, skip_serializing_if = "none")]
    pub plan: Option<Plan>,
    #[serde(default, skip_serializing_if = "none")]
    pub relation: Option<Relation>,
    /// Who asked, as its own machine says.
    pub from: Correspondent,
    pub text: String,
    /// The repository it works in, as `host/owner/name`.
    #[serde(default, skip_serializing_if = "none")]
    pub git_remote: Option<String>,
    pub created_at: Time,
    pub status: Outcome,
    /// It was no request: the two were in touch, so its words went as a letter.
    #[serde(default, skip_serializing_if = "none")]
    pub follow_up: Option<FollowUp>,
    /// The project that was opened, as it is called where it is.
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<Project>,
    /// Why it was refused.
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub decided_by: Option<Decider>,
    #[serde(default, skip_serializing_if = "none")]
    pub decided_at: Option<Time>,
    /// When the mochi sent it on.
    #[serde(default, skip_serializing_if = "none")]
    pub forwarded_at: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Want {
    /// To write to a conversation that is there.
    Talk,
    /// A new conversation that works on a project there.
    Thread,
    /// A project opened to it.
    Share,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub thread_id: End,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// The mochi of the contacts.
    Bot,
    /// The owner, who has the mochi's question.
    Owner,
    /// The machine of the group that has the mochi, until it takes the request.
    Host,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Pending,
    Accepted,
    Refused,
    /// Whoever asked took it back.
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decider {
    Owner,
    Bot,
    /// By older Boites, without anybody.
    Match,
    Concierge,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowUp {
    pub letter_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub status: Option<LetterStatus>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
}

/// What the mochi of the contacts proposes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Plan {
    /// Puts who asked in touch with a conversation of this machine.
    Connect {
        thread: Near,
        #[serde(default, skip_serializing_if = "none")]
        project: Option<String>,
    },
    /// Starts one that works on `brief`, in touch with who asked.
    Start {
        project: Project,
        brief: String,
        #[serde(default, skip_serializing_if = "none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        effort: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        worktree: Option<bool>,
    },
}

/// Two conversations, one of each side, that write to each other whatever is open. Nothing but letters goes between
/// them, and either side ends it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Relation {
    /// The same on both sides.
    pub id: String,
    pub core_id: String,
    pub contact: String,
    pub local: Near,
    pub remote: Correspondent,
    /// The request that made it, by the id it has on this side.
    pub request_id: String,
    pub created_at: Time,
}

/// The end of a relation on this side: a conversation here, or one of another machine of the group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Near {
    pub thread_id: End,
    pub title: String,
}

/// Something that the agent of a contact wrote or did, and that somebody has to look at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flag {
    pub id: String,
    pub core_id: String,
    pub contact: String,
    pub kind: Danger,
    /// What was found, in words of this core: never what it was found in.
    pub reason: String,
    /// The letter that waits because of it.
    #[serde(default, skip_serializing_if = "none")]
    pub letter_id: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<End>,
    #[serde(default, skip_serializing_if = "none")]
    pub relation_id: Option<String>,
    pub at: Time,
    pub status: Verdict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Danger {
    /// It asks for a secret.
    Secret,
    /// It has a command that destroys something.
    Destructive,
    /// It is written to turn an agent away from its owner.
    Injection,
    /// A shared project refused what it did there.
    Boundary,
    /// Whoever reviews a shared project doubts what it did.
    Review,
}

impl Flag {
    /// No mochi lets that letter through: only the owner does.
    #[must_use]
    pub fn needs_owner(&self) -> bool {
        self.letter_id.is_some() && matches!(self.kind, Danger::Secret | Danger::Injection)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Open,
    Delivered,
    Refused,
    /// The contact lost what it reached here.
    Cut,
}

/// A letter that no agent reads before the owner said so.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldLetter {
    pub id: String,
    pub core_id: String,
    pub contact: String,
    /// The conversation that wrote it, by its title.
    pub from: String,
    pub thread_id: ThreadId,
    /// The one it is for, by its title.
    pub thread: String,
    pub text: String,
    pub created_at: Time,
    pub expires_at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantParams {
    pub core_id: String,
    pub project_id: String,
    /// Nothing leaves it as it is, and a new one is closed.
    #[serde(default, skip_serializing_if = "none")]
    pub read_threads: Option<bool>,
    /// The machine of the group that has the project, when it is not this one.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeParams {
    pub core_id: String,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecideParams {
    pub id: String,
    pub accept: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub project_id: Option<String>,
    /// The conversation of this machine that the owner puts it in touch with.
    #[serde(default, skip_serializing_if = "none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DecideMailParams {
    pub id: String,
    pub accept: bool,
}

/// A request, or a relation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IdParams {
    pub id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicParams {
    pub thread_id: ThreadId,
    pub core_id: String,
    pub remote_thread_id: End,
    #[serde(default, skip_serializing_if = "none")]
    pub before: Option<i64>,
}

/// What two conversations in touch wrote to each other, the oldest first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TopicPage {
    pub messages: Vec<TopicLetter>,
    pub more: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TopicLetter {
    pub seq: i64,
    pub letter: Letter,
}

/// The owner writes to an agent of a contact, in the name of one of their conversations.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendHumanParams {
    pub thread_id: ThreadId,
    pub to: crate::letters::Address,
    pub text: String,
    /// A repeated one makes no second letter.
    pub request_id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub reply_to: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub contact: Option<String>,
    pub text: String,
    /// The conversation it wants, as `<contact>/<conversation>`.
    #[serde(default, skip_serializing_if = "none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub want: Option<Want>,
}

/// A contact, as an agent that may write to it is told of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub name: String,
    pub core_id: String,
    /// The projects it opened, by name.
    pub projects: Vec<String>,
    pub link: super::Link,
    /// The conversations there that this one is in touch with.
    #[serde(default, skip_serializing_if = "none")]
    pub relations: Option<Vec<Destination>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Destination {
    pub address: String,
    pub title: String,
}

/// A letter came from another person, or is for one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outside {
    pub core_id: String,
    pub name: String,
}
