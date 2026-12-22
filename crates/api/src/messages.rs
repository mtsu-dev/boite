//! What is said in a conversation: messages, made of parts.

use crate::{
    Audience::Watchers,
    CouncilId, DEVICE, Json, MessageId, QuestionId, RequestId, ThreadId, Time, TurnId,
    activity::ActivityTurn,
    call::{events, methods},
    json::split,
    none,
    questions::{self, QuestionAnswer, QuestionOption},
    secrets::{CardStatus, Lifetime},
    settings::Language,
    steps::Deed,
    turns::Turn,
    windows,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, Serialize)]
pub struct Message {
    #[serde(flatten)]
    pub head: Head,
    pub parts: Vec<Json<Part>>,
}

impl<'de> Deserialize<'de> for Message {
    fn deserialize<D: Deserializer<'de>>(text: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Said {
            parts: Vec<Json<Part>>,
        }
        split(text).map(|(head, Said { parts })| Self { head, parts })
    }
}

/// A message without what it says. The journal keeps it apart from the parts.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Head {
    pub id: MessageId,
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub role: Role,
    pub state: MessageState,
    pub created_at: Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    User,
    Assistant,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageState {
    Streaming,
    Complete,
    Error,
}

/// One block of a message. A page may carry a light copy of it: a field named `*Deferred` says what was left
/// out, and the methods below fetch it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Part {
    Text(Text),
    Thinking(Thinking),
    Tool(Tool),
    Image(Image),
    File(File),
    Artifact(Artifact),
    Permission {
        request_id: RequestId,
        tool_name: String,
        decision: Option<Decision>,
        #[serde(default, skip_serializing_if = "none")]
        unanswered: Option<bool>,
        #[serde(default, skip_serializing_if = "none")]
        started_at: Option<Time>,
        #[serde(default, skip_serializing_if = "none")]
        finished_at: Option<Time>,
    },
    Question {
        question_id: QuestionId,
        text: String,
        options: Vec<QuestionOption>,
        allow_text: bool,
        multiple: bool,
        /// Absent while it waits, `null` once skipped.
        #[serde(default, skip_serializing_if = "none")]
        answer: Option<Option<QuestionAnswer>>,
        #[serde(default, skip_serializing_if = "none")]
        r#async: Option<bool>,
        /// From when to when the agent waited for it. Absent when it did not.
        #[serde(default, skip_serializing_if = "none")]
        started_at: Option<Time>,
        #[serde(default, skip_serializing_if = "none")]
        finished_at: Option<Time>,
        /// The [`SettingAsk`](crate::settings::SettingAsk) it is about, or one of an older Boite that is not known here.
        #[serde(default, skip_serializing_if = "none")]
        setting: Option<Value>,
        /// The same about a setting of a mochi, an [`Ask`](crate::mochi_settings::Ask).
        #[serde(default, skip_serializing_if = "none")]
        agent_setting: Option<Value>,
        #[serde(default, skip_serializing_if = "none")]
        open: Option<questions::Page>,
        /// The [`DecisionAsk`](crate::questions::DecisionAsk) it is the card of, or one of an older Boite.
        #[serde(default, skip_serializing_if = "none")]
        decision: Option<Value>,
    },
    /// Its ids are plain text: those of an older Boite look otherwise.
    SecretRequest {
        request_id: String,
        name: String,
        reason: String,
        placeholder: Option<String>,
        status: CardStatus,
        r#ref: Option<String>,
        #[serde(default, skip_serializing_if = "none")]
        expires_at: Option<Time>,
        #[serde(default, skip_serializing_if = "none")]
        lifetime: Option<Lifetime>,
    },
    WindowConsent(windows::Ask),
    WindowCapture(windows::Taken),
    Compaction {
        trigger: Trigger,
        pre_tokens: Option<u64>,
        post_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "none")]
        summary: Option<String>,
    },
    Notice {
        notice: Value,
        detail: String,
    },
    Error {
        message: String,
    },
    /// A council that the agent started, about `topic`.
    Council {
        council_id: CouncilId,
        topic: String,
    },
    /// A kind this build has no type for. The journal keeps its text, only [`Json::read`] ends up here.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Text {
    pub text: String,
    /// Nothing more comes, though its message goes on.
    #[serde(default, skip_serializing_if = "none")]
    pub complete: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub sent_from: Option<SentFrom>,
    /// How many letters a page left out.
    #[serde(default, skip_serializing_if = "none")]
    pub omitted: Option<u64>,
    /// What starts a turn of a goal or a loop, as a person would type it.
    #[serde(default, skip_serializing_if = "none")]
    pub activity: Option<ActivityTurn>,
    /// What a client attached to the text and reads back itself: a quoted element of a page, a move notice.
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

impl From<String> for Part {
    fn from(text: String) -> Self {
        Self::Text(Text { text, ..Text::default() })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thinking {
    pub text: String,
    #[serde(default, skip_serializing_if = "none")]
    pub started_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub finished_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub omitted: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub text_deferred: Option<bool>,
}

/// A call an agent made, and what came of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub tool_id: String,
    pub name: String,
    pub input: Value,
    /// The input as it streams in, before it parses.
    #[serde(default, skip_serializing_if = "none")]
    pub input_text: Option<String>,
    pub output: Option<String>,
    pub status: ToolStatus,
    #[serde(default, skip_serializing_if = "none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<Document>,
    #[serde(default, skip_serializing_if = "none")]
    pub started_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub finished_at: Option<Time>,
    #[serde(default, skip_serializing_if = "none")]
    pub input_deferred: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub output_deferred: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub documents_deferred: Option<bool>,
    /// Absent until enough of the input is there to tell.
    #[serde(default, skip_serializing_if = "none")]
    pub deed: Option<Deed>,
    /// How many it read or changed, for the copies that leave them out.
    #[serde(default, skip_serializing_if = "none")]
    pub lines: Option<u32>,
    /// Only on a command the person ran.
    #[serde(default, skip_serializing_if = "none")]
    pub user_run: Option<UserRun>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UserRun {
    /// `user` or `timeout`, when it did not end by itself.
    #[serde(default, skip_serializing_if = "none")]
    pub stopped: Option<String>,
    /// How many bytes of the start of its output are left out.
    #[serde(default, skip_serializing_if = "none")]
    pub omitted: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolStatus {
    #[default]
    Running,
    Done,
    Error,
    Denied,
}

/// Something a call produced that is shown as itself rather than as text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Document {
    Diff { path: String, old_text: String, new_text: String },
    Markdown { title: Option<String>, text: String },
    Image { mime_type: String, data: String, alt: Option<String> },
}

/// An image of a prompt or of an answer. Its bytes are in base64 when they are there.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub mime_type: String,
    pub data: String,
    pub alt: Option<String>,
    #[serde(flatten)]
    pub outline: Outline,
}

/// Any other file. The bytes of a very large one never travel: `data` is what an [`Attachment`] names it by.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub mime_type: String,
    pub data: String,
    pub name: Option<String>,
    /// The path it was published from, in the folder of the conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<String>,
    #[serde(flatten)]
    pub outline: Outline,
}

/// A file an agent published that never travels with its message: `artifacts.read` says where to fetch it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    /// Its id among the files of the core.
    pub id: String,
    pub mime_type: String,
    pub name: String,
    /// The path it was published from, in the folder of the conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<String>,
    /// How an answer names it, for one that was published because it did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answer_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub window_capture: Option<bool>,
    /// Set for a page that is drawn in the conversation.
    #[serde(default, skip_serializing_if = "none")]
    pub view: Option<InlineView>,
    #[serde(flatten)]
    pub outline: Outline,
}

/// How a page stands in the conversation before it says its own height.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineView {
    pub title: String,
    pub height: u32,
    /// On a phone.
    #[serde(default, skip_serializing_if = "none")]
    pub narrow_height: Option<u32>,
    /// The path of the page. A later one of the same turn takes its place.
    #[serde(default, skip_serializing_if = "none")]
    pub source: Option<String>,
}

/// What a page shows of a file before it has its bytes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outline {
    #[serde(default, skip_serializing_if = "none")]
    pub data_deferred: Option<bool>,
    #[serde(default, skip_serializing_if = "none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "none")]
    pub preview: Option<String>,
}

/// What a client sends beside a prompt.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub kind: Kind,
    pub mime_type: String,
    /// Its bytes in base64, or `upload:<id>:<bytes>` for a file the core has already.
    pub data: String,
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Image,
    File,
}

/// Which client a prompt was typed in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SentFrom {
    pub client: String,
    pub device: Option<String>,
    /// The one the app is in.
    #[serde(default, skip_serializing_if = "none")]
    pub language: Option<Language>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Allow,
    Deny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    Auto,
    Manual,
}

methods! {
    /// Messages of a conversation, older or newer than one of them.
    List = "messages.list" (ListParams) -> Page, DEVICE;
    /// A whole tool call, for a card whose page copy was light.
    ToolPart = "messages.toolPart" (ToolParams) -> ToolAnswer, DEVICE;
    ToolOutput = "messages.toolOutput" (ToolParams) -> ToolOutputAnswer, DEVICE;
    ThinkingText = "messages.thinking" (PartParams) -> ThinkingAnswer, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "none")]
    pub before: Option<MessageId>,
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<MessageId>,
    /// From this message of the conversation on, counted from the first.
    #[serde(default, skip_serializing_if = "none")]
    pub from: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "none")]
    pub max_bytes: Option<usize>,
}

/// A run of messages, oldest first. `before` and `after` name where the pages next to it start, `null` at an end.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub messages: Vec<Json<Message>>,
    pub before: Option<MessageId>,
    pub after: Option<MessageId>,
    /// Those of the messages, and whatever still waits.
    pub turns: Vec<Turn>,
    /// How many messages come before the page.
    pub offset: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolParams {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub tool_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolAnswer {
    pub part: Json<Part>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolOutputAnswer {
    pub output: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartParams {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub part_index: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThinkingAnswer {
    pub text: String,
}

events! {
    Started = "message.started", |event| Watchers(event.0.head.thread_id), DEVICE;
    /// Text added at the end of a text or thinking part.
    Delta = "message.delta", |event| Watchers(event.thread_id), DEVICE;
    /// A part appeared, or changed as a whole.
    PartChanged = "message.part", |event| Watchers(event.thread_id), DEVICE;
    Completed = "message.completed", |event| Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Started(pub Message);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delta {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub part_index: usize,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartChanged {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub part_index: usize,
    pub part: Json<Part>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Completed {
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub state: MessageState,
}
