//! What the core and the agent that repeats write to each other, one a line.

use crate::Background;
use api::{
    messages::Tool,
    providers::Model,
    questions::QuestionOption,
    threads::{BackgroundState, Command, Task},
    turns::Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What the core writes to it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// The line it says of the images of the next prompt.
    See(String),
    Prompt(String),
    /// More for the turn that runs, and the message it is from.
    Add {
        text: String,
        message: Option<i64>,
    },
    /// Nothing when the question was skipped.
    Answer(Option<String>),
    Interrupt,
    Compact,
}

/// What it writes back.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    Session(String),
    Models(Vec<Model>),
    Commands(Vec<Command>),
    Text(String),
    Thinking(String),
    Tool(Box<Tool>),
    /// More of the input of a call, or of its output.
    Typed {
        id: String,
        text: String,
    },
    Printed {
        id: String,
        text: String,
    },
    Ask {
        id: String,
        text: String,
        options: Vec<QuestionOption>,
        /// Whether only its options answer it.
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        multiple: bool,
        waits: bool,
    },
    Allow {
        id: String,
        tool: String,
        input: Value,
        description: Option<String>,
    },
    Tasks(Vec<Task>),
    Suggest(String),
    Context(u64),
    /// How much of its plan is used, in percent.
    Used(f64),
    Notice(String),
    /// This much of an answer came before its request was cut.
    Cut(String),
    /// Nothing after when it will only know with its next request.
    Compacted {
        before: Option<u64>,
        after: Option<u64>,
        /// Whether the person asked for it.
        #[serde(default)]
        asked: bool,
    },
    /// What runs beside its turns.
    Left(Option<String>),
    /// The same, each with what it is.
    Beside(Vec<Background>),
    /// How one of them ended.
    Over {
        id: String,
        state: BackgroundState,
    },
    /// It starts a turn by itself.
    Begin(String),
    /// This message came after its turn.
    Untold(i64),
    /// It has read this message, which was added to its turn.
    Taken(i64),
    /// The words it said in a turn that does not reach its end.
    Spent(u64),
    /// What the turn used, where words do not stand for tokens.
    Cost(Usage),
    /// It is there, and says nothing more of itself.
    Alive,
    /// It takes what is added to this turn.
    Hears,
    Failed(String),
    Busy(String),
    Limit(i64),
    Lost,
    SignedOut,
    Stopped,
    /// How long its cache lives after this turn, in seconds.
    Cached(u32),
    Done {
        words: u64,
    },
}
