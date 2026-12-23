//! What an agent starts with.

use api::{context::ContextMode, threads::PermissionMode};
use serde::{Deserialize, Serialize};

/// What an agent is started with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// The agent's executable, and the arguments its file asks for.
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    pub permission_mode: PermissionMode,
    /// The conversation to go on with, as [`Event::Session`](crate::Event::Session) named it.
    pub resume: Option<String>,
    /// Where in it to go on from, after a rewind or in a fork: the agent works on a copy, and the original stays whole.
    pub resume_at: Option<String>,
    /// The folder the account's credentials live in, when it is not the agent's own default.
    pub home: Option<String>,
    /// What Boite adds to the agent's instructions.
    pub instructions: String,
    /// One question and its answer: no tool, nothing of what the person set up, and nothing kept. Only for a protocol
    /// that [can](crate::Protocol::answers_bare).
    pub bare: bool,
    /// It is not to write down what is said, so no other process can go on with it. Not every agent can be asked that.
    pub private: bool,
    /// What of its own it starts with, when that is not everything.
    pub context: Option<ContextMode>,
    /// It works for a mochi, from the brain of that one: nothing that the person set up for their own conversations
    /// reaches it, as far as the agent can leave it out.
    pub mochi: bool,
    /// The MCP servers it has through Boite.
    pub servers: Vec<Server>,
    /// The name of its conversation. It is only told when it begins one.
    pub title: String,
    /// The instruction files that it would read twice, being in a copy of the folder that they are in.
    pub repeated: Vec<String>,
    /// It guesses what the person may ask next.
    pub suggests: bool,
    /// It says in a few words what each of its batches of calls did.
    pub sums_up: bool,
    /// It can have Boite show a picture that is outside of its folder, and is told of one that nobody would see.
    pub attaches: bool,
    /// It was asked to say little while it works.
    pub is_brief: bool,
    /// How many tokens its window may hold before it sums them up by itself, in the middle of a turn too.
    pub compact_at: Option<u64>,
    /// What the person wants a summary of the conversation to keep.
    pub summary_focus: Option<String>,
    /// It works for somebody who is not at this machine: it is [held in](crate::protected).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protected: Option<Protected>,
}

impl Session {
    /// The same without what only counts when a process starts: two that are equal then can use the same one.
    pub fn running(self) -> Self {
        Self { resume: None, resume_at: None, title: String::new(), repeated: vec![], ..self }
    }

    /// The model to ask for. `default` is Boite's word for the one of the person's own configuration.
    pub fn asked_model(&self) -> Option<&str> {
        self.model.as_deref().filter(|model| *model != "default")
    }
}

/// What an agent that works for somebody else is held in by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Protected {
    /// Another one once it is held to something else.
    pub edition: String,
    /// A folder of its own, for what it reads instead of the person's files.
    pub folder: String,
    /// Whether it may use the tools.
    pub tools: bool,
}

/// An MCP server of the person, at an address of this machine that the [token](TOKEN) of the agent opens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Server {
    pub name: String,
    pub url: String,
    /// Another one once the server is not the same any more.
    pub edition: u64,
}

/// What stands for the token of an agent in all that a codec writes, and is as long. Nobody but the agent gets the real
/// one: the journal keeps what is written.
pub const TOKEN: &str = "{{ the token that Boite gave to the agent it starts here }}-----";

/// The process to start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub env: Env,
}

/// Variables to set, or to remove with `None`.
pub type Env = Vec<(String, Option<String>)>;
