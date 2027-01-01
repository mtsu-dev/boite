//! Questions: an agent asks a person to choose, or to say.

pub mod told;

use crate::{
    AGENT,
    Audience::Watchers,
    DEVICE, Done, QuestionId, ThreadId, Time, TurnId,
    call::{events, methods},
    mails,
    messages::{Attachment, Kind},
    mochi_settings, none,
    panel::Surface,
    settings::SettingAsk,
    threads::AboutParams,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: QuestionId,
    pub thread_id: ThreadId,
    pub turn_id: TurnId,
    pub text: String,
    pub options: Vec<QuestionOption>,
    pub allow_text: bool,
    pub multiple: bool,
    /// The agent works on without the answer.
    #[serde(default, skip_serializing_if = "none")]
    pub r#async: Option<bool>,
    /// Beside `async`: the agent asked with the tool of its harness, or waits in a command. It is no card left aside.
    #[serde(default, skip_serializing_if = "none")]
    pub pressing: Option<bool>,
    /// It is a card about a setting, which closes by itself once the person changes it.
    #[serde(default, skip_serializing_if = "none")]
    pub setting: Option<SettingAsk>,
    /// The same, about a setting of a mochi.
    #[serde(default, skip_serializing_if = "none")]
    pub agent_setting: Option<mochi_settings::Ask>,
    /// Its answer changes what a conversation runs on, and nobody but the owner gives it.
    #[serde(default, skip_serializing_if = "none")]
    pub model_switch: Option<bool>,
    /// Where the person has to go before they can answer, such as a sign-in.
    #[serde(default, skip_serializing_if = "none")]
    pub open: Option<Page>,
    /// It is the card of a mochi that waits for a Go.
    #[serde(default, skip_serializing_if = "none")]
    pub decision: Option<DecisionAsk>,
    /// Its button opens the page where the person lets a mochi read their mail, and that closes it.
    #[serde(default, skip_serializing_if = "none")]
    pub mail_access: Option<mails::AccessAsk>,
    pub created_at: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub url: String,
}

impl Question {
    /// Whether it is more than a card that an agent left on its way.
    pub fn is_pressing(&self) -> bool {
        self.r#async != Some(true) || self.pressing == Some(true)
    }

    /// Whether it is about a setting of Boite or of a mochi, which stands whatever its agent does next.
    pub fn is_of_settings(&self) -> bool {
        self.setting.is_some() || self.agent_setting.is_some()
    }

    /// Nobody else says what becomes of it: no parent, and no mochi.
    pub fn is_for_owner(&self) -> bool {
        self.is_of_settings() || self.model_switch.is_some() || self.decision.is_some() || self.mail_access.is_some()
    }

    /// It is answered only where all of it is seen: it takes more than one of its words, lets something change or be read,
    /// or sends the person elsewhere first.
    pub fn is_card(&self) -> bool {
        self.multiple || self.open.is_some() || self.is_for_owner()
    }
}

/// What a mochi is about to do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionAsk {
    /// Exactly what goes.
    pub lines: Vec<String>,
    /// What it leaves undone.
    pub not_done: String,
    /// What a person may look at first: a file, the changes or a page.
    #[serde(default, skip_serializing_if = "none")]
    pub review: Option<Surface>,
    /// The mail it would read. Only the core writes such a card.
    #[serde(default, skip_serializing_if = "none")]
    pub mail: Option<mails::Plan>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionAnswer {
    pub option_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
    /// The files given with it, whose paths the agent was told.
    #[serde(default, skip_serializing_if = "none")]
    pub attachments: Option<Vec<AnsweredFile>>,
    /// What the setting of a card about one holds now.
    #[serde(default, deserialize_with = "crate::rules::some", skip_serializing_if = "none")]
    pub value: Option<Value>,
    /// The command gave it with nobody at a terminal. Only the core says so.
    #[serde(default, skip_serializing_if = "none")]
    pub by_script: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnsweredFile {
    /// Keeps the file for as long as the answer.
    #[serde(default, skip_serializing_if = "none")]
    pub upload_id: Option<String>,
    pub kind: Kind,
    pub mime_type: String,
    pub name: Option<String>,
    pub bytes: u64,
}

methods! {
    /// An agent asks and works on. The answer comes to it as a message.
    Ask = "questions.ask" (AskParams) -> AskAnswer, AGENT;
    /// The same, and the answer if it comes in time, which is no message then.
    AskAndWait = "questions.askAndWait" (AskAndWaitParams) -> Waited, AGENT;
    List = "questions.list" (AboutParams) -> Vec<Question>, DEVICE | AGENT;
    Answer = "questions.answer" (AnswerParams) -> Done, DEVICE;
    Skip = "questions.skip" (SkipParams) -> Done, DEVICE;
    /// An agent takes back a card that it asked, while nobody has answered it.
    Withdraw = "questions.withdraw" (SkipParams) -> Done, AGENT;
    /// Shows the page of a question, or what the card of a decision has a person look at first.
    OpenPage = "questions.openPage" (SkipParams) -> Opened, DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerParams {
    pub thread_id: ThreadId,
    pub question_id: QuestionId,
    #[serde(flatten)]
    pub answer: QuestionAnswer,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

impl AnswerParams {
    pub fn new(thread_id: ThreadId, question_id: QuestionId, answer: QuestionAnswer) -> Self {
        Self { thread_id, question_id, answer, attachments: vec![] }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipParams {
    pub thread_id: ThreadId,
    pub question_id: QuestionId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskParams {
    pub thread_id: ThreadId,
    pub text: String,
    /// What to choose from. None makes a question to answer in words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// A boolean. Anything else is refused with the other limits of a card.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub multiple: Value,
    #[serde(default, skip_serializing_if = "none")]
    pub open: Option<String>,
    /// Makes the card of a decision, which only a mochi has.
    #[serde(default, skip_serializing_if = "none")]
    pub decision: Option<DecisionAsk>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskAndWaitParams {
    #[serde(flatten)]
    pub asked: AskParams,
    /// At most [`WAIT`](crate::talk::WAIT).
    pub timeout_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waited {
    pub question_id: QuestionId,
    pub state: WaitState,
    /// What was chosen, then on a line of its own what was written.
    #[serde(default, skip_serializing_if = "none")]
    pub text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaitState {
    Answered,
    /// Closed without an answer.
    Skipped,
    /// None came in time. It will come as a message.
    Waiting,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    #[serde(flatten)]
    pub done: Done,
    /// The tab that a page is in.
    #[serde(default, skip_serializing_if = "none")]
    pub tab_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskAnswer {
    pub question_id: QuestionId,
}

events! {
    Asked = "question.asked", |event| Watchers(event.0.thread_id), DEVICE;
    Answered = "question.answered", |event| Watchers(event.thread_id), DEVICE;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Asked(pub Question);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answered {
    pub question_id: QuestionId,
    pub thread_id: ThreadId,
    /// `null` when it was skipped.
    pub answer: Option<QuestionAnswer>,
}
