//! What a codec makes of what an agent writes.

use crate::Prompt;
use api::{
    accounts::Limits,
    hooks::Ran,
    logs::Level,
    messages::{Part, Tool},
    providers::Model,
    questions::QuestionOption,
    threads::{self, BackgroundKind, BackgroundState, Breakdown, PermissionMode, Phase},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a codec answers to one line or one command.
#[derive(Debug, Default)]
pub struct Out {
    pub events: Vec<Event>,
    /// What to write to the agent, whole lines.
    pub stdin: String,
}

impl Out {
    /// Text that comes in several pieces is one event: what follows on is added to it.
    pub fn event(&mut self, event: Event) {
        match (self.events.last_mut(), event) {
            (Some(Event::Text(text)), Event::Text(more)) | (Some(Event::Thinking(text)), Event::Thinking(more)) => {
                text.push_str(&more);
            }
            (Some(Event::Input { tool_id, text }), Event::Input { tool_id: same, text: more })
            | (Some(Event::Output { tool_id, text }), Event::Output { tool_id: same, text: more })
                if *tool_id == same =>
            {
                text.push_str(&more);
            }
            (_, event) => self.events.push(event),
        }
    }

    /// The agent did not take this. What was added to a turn is told in another one.
    pub fn untold(&mut self, prompt: &Prompt) {
        self.events.extend(prompt.added.map(Event::Untold));
    }

    /// One line of JSON for the agent.
    pub fn send(&mut self, message: &impl Serialize) {
        self.stdin += &serde_json::to_string(message).expect("a message serialises");
        self.stdin.push('\n');
    }
}

/// What happened in the agent, in words every agent shares.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The agent's own name for the conversation. A later launch resumes it.
    Session {
        id: String,
        resume_at: Option<String>,
    },
    /// The file the conversation is in now that the turn is over. Its last line says where to [go on
    /// from](crate::Session::resume_at).
    Wrote(String),
    /// More of the answer.
    Text(String),
    /// More of the reasoning.
    Thinking(String),
    /// A call, new or changed, whole each time. `tool_id` says which.
    Tool(Box<Tool>),
    /// More of the input of a call, while the model writes it. The call came before without any, and comes whole once
    /// it is complete.
    Input {
        tool_id: String,
        text: String,
    },
    /// More of the output of a call, while it runs. The call comes whole once it has ended.
    Output {
        tool_id: String,
        text: String,
    },
    /// Anything else a message shows: an image, a compaction, a notice, an error.
    Part(Box<PartEvent>),
    /// The model is asked again: what comes answers the request of that name.
    Request(String),
    /// Nothing of the answer to that request counts: it was cut and comes again, or another model takes it over.
    TakeBack(String),
    /// What comes next is a part of its own, though it is of the same kind.
    Apart,
    /// The thoughts that came last were words for the person.
    Aloud,
    /// What a few calls did together, in a few words.
    Label {
        tool_ids: Vec<String>,
        text: String,
    },
    /// A hook of the person ran, or was passed over.
    Hook(Ran),
    /// The agent waits for an answer: [`Command::Answer`](crate::Command::Answer) with the same `id`.
    Ask(Box<Ask>),
    /// The same for a file it wants to write, which the person allows without being asked as long as it is one of the
    /// folder. Where its path leads is for the core to see.
    Edit {
        ask: Box<Ask>,
        path: String,
    },
    /// It asks and works on: the answer is a prompt.
    Question {
        text: String,
        options: Vec<QuestionOption>,
    },
    /// It no longer waits for that one.
    Withdraw(String),
    /// Something else than the person allowed that one.
    Granted(String),
    /// It does not take the permission mode that it was [asked to](crate::Codec::allow) after all. It stops, and its turn
    /// goes on with the mode of a new prompt.
    StartsOver,
    /// What it is busy with.
    Progress {
        phase: Phase,
        detail: Option<String>,
    },
    /// What the turn used so far, in total.
    Usage(Usage),
    /// What was not in it yet when the turn before this moment ended.
    Late(Usage),
    /// How full the window is.
    Context {
        tokens: u64,
        window: Option<u64>,
        breakdown: Option<Breakdown>,
    },
    /// It counts what a conversation costs from zero again when another process goes on with it.
    CountsAnew,
    /// It summed up the conversation, and says later how full the window is now.
    Emptied,
    /// It summed up the conversation because it was asked to: another one goes on with this in the place of what was said.
    Summed(String),
    /// It sums up its conversation long before it has to, beside its work. It says so once in a while, in these words, and
    /// no copy of a conversation is compacted for it from then on.
    SumsUpEarly(String),
    /// What the conversation has used, said while nothing tells how full its window is: the next process knows an old
    /// count by it.
    Billed(u64),
    /// A request of the conversation wrote in the prompt cache of its provider, or only read it. A read keeps it for as
    /// long again as what wrote it.
    Cached(Option<Cached>),
    /// The model that answers, when it is not the one asked for.
    Model(String),
    /// How hard the turn thinks from here on, as it was [asked to](crate::Codec::retune).
    Effort(Option<String>),
    /// The same before its agent was told what the turn is for, so it starts on it.
    Begins(Option<String>),
    /// How fast it works from here on.
    Speed(Option<String>),
    /// It took the permission mode that it was asked to [allow](crate::Codec::allow), or `None` when it did not.
    Mode(Option<PermissionMode>),
    Commands(Vec<threads::Command>),
    /// The models it offers this account, when its provider's file does not say.
    Models(Vec<Model>),
    /// What it lets a new conversation of the account choose, for one it goes on with and says nothing of:
    /// [`Session::known`](crate::Session::known). Only its codec reads it.
    Offers(Value),
    /// Something went another way than it was asked to, and whoever reads the log has to know.
    Log(Level, String),
    /// How much of the plan is used.
    Limits(Limits),
    /// The agent's own to-do list, whole each time.
    Tasks(Vec<threads::Task>),
    /// What it left running, whole each time. It outlives the turn, and keeps the process open.
    Background(Vec<Background>),
    /// How one of these ended, told before it is no longer among them or after.
    Over {
        id: String,
        state: BackgroundState,
    },
    /// What it will start by itself, each in its own words, whole each time. Its process alone knows of them, so they
    /// keep it open.
    Jobs(Vec<String>),
    /// What the person might ask next.
    Suggestion(String),
    /// What this message [added](Prompt::added) to a turn never reached the agent, which takes nothing more in that turn.
    Untold(i64),
    /// The agent has read what this message added to its turn.
    Taken(i64),
    /// What only the log of this core has to say.
    Warning(String),
    /// The agent starts a turn by itself, because something it left running ended.
    Begin {
        text: String,
        label: Option<String>,
        /// It had asked for this one, and may no longer be wanted.
        is_wake: bool,
    },
    /// The turn is over. Nothing but a new prompt or [`Event::Begin`] starts another.
    Done(Outcome),
}

impl Event {
    pub fn tool(tool: Tool) -> Self {
        Self::Tool(Box::new(tool))
    }

    pub fn part(part: Part) -> Self {
        Self::Part(Box::new(PartEvent(part)))
    }

    /// It is busy with something that needs no more words.
    pub fn phase(phase: Phase) -> Self {
        Self::Progress { phase, detail: None }
    }
}

/// How long a provider keeps what it has in its prompt cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cached {
    pub seconds: u32,
    /// It may keep it until then, and does not promise it.
    pub most: Option<u32>,
    /// The agent said it. Otherwise it is what the provider publishes.
    pub reported: bool,
}

/// Something that runs beside the conversation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Background {
    pub id: String,
    pub kind: BackgroundKind,
    pub description: String,
    /// The call that started it.
    pub tool_id: Option<String>,
}

/// A part, compared by its JSON.
#[derive(Clone, Debug)]
pub struct PartEvent(pub Part);

impl PartialEq for PartEvent {
    fn eq(&self, other: &Self) -> bool {
        api::to_value(&self.0).ok() == api::to_value(&other.0).ok()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// The agent's own name for the request.
    pub id: String,
    pub about: About,
}

#[derive(Clone, Debug, PartialEq)]
pub enum About {
    /// `path` is the one file it reaches, where the agent lets a whole folder be allowed.
    Permission { tool: String, input: Value, description: Option<String>, path: Option<String> },
    Question {
        text: String,
        options: Vec<QuestionOption>,
        allow_text: bool,
        multiple: bool,
        /// Whether the agent has to have the answer itself. A question of its model does not: that one goes on with
        /// [`LATER`](crate::command::LATER), and has the answer as a message.
        waits: bool,
    },
}

/// How a turn ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    Done,
    /// It was asked to stop, and did.
    Stopped,
    Failed {
        why: Failure,
        message: String,
    },
}

/// What a failure calls for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    /// Signing in again.
    SignedOut,
    /// Waiting for the plan's limit to reset, at that time in milliseconds when the agent said it.
    Limit { resets_at: Option<i64> },
    /// The same of a cap on what is spent. A time in its message is not when that ends.
    Cap { resets_at: Option<i64> },
    /// The same as a limit, for as many milliseconds from now.
    LimitFor { millis: i64 },
    /// Paying, or another model: the budget of whoever pays by the token is spent.
    Unpaid,
    /// Trying again in a moment.
    Busy,
    /// Telling it again what was said: it no longer has the conversation it was to resume.
    Lost,
    /// Trying once more to open the conversation: it may be gone, or only out of reach. The second time in a row, it is
    /// gone.
    Unsure,
    /// A smaller context: what every request carries fills it, and it would fail the same way again.
    Full,
    /// Reading the message.
    Other,
}

impl Failure {
    /// Whether the same model fails the same way until time passes or a person does something.
    pub fn lasts(self) -> bool {
        match self {
            Self::SignedOut | Self::Limit { .. } | Self::Cap { .. } | Self::LimitFor { .. } | Self::Unpaid => true,
            Self::Busy | Self::Lost | Self::Unsure | Self::Full | Self::Other => false,
        }
    }
}
