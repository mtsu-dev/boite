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
    /// It works for somebody who is not at this machine: it is [held in](crate::protected).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protected: Option<Protected>,
}

impl Session {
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
