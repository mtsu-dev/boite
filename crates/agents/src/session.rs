//! What an agent starts with.

use api::{context::ContextMode, threads::PermissionMode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What an agent is started with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// The agent's executable, and the arguments its file asks for.
    pub program: String,
    pub args: Vec<String>,
    /// What people call it, for what is said of it.
    pub name: String,
    /// What its provider's file says it does in a way of its own.
    pub quirks: Vec<String>,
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
    /// It is only asked what it offers: no prompt comes, and it chooses nothing but the model whose levels are wanted.
    pub look: bool,
    /// What of its own it starts with, when that is not everything.
    pub context: Option<ContextMode>,
    /// It works for a mochi, from the brain of that one: nothing that the person set up for their own conversations
    /// reaches it, as far as the agent can leave it out.
    pub mochi: bool,
    /// The MCP servers it has through Boite.
    pub servers: Vec<Server>,
    /// What an earlier conversation of the account said that the agent offers, as [`Event::Offers`](crate::Event::Offers)
    /// told it.
    pub known: Value,
    /// How the names of the models begin that Boite adds to those the agent knows. It takes them without listing them.
    pub added: Option<String>,
    /// What the conversation to go on with cost so far in dollars, as far as the journal knows.
    pub spent: Option<f64>,
    /// What to ask for in the place of `/compact`, for an agent that has none.
    pub summary: Option<String>,
    /// It has to work in the very permission mode that is asked for, or not at all.
    pub strict: bool,
    /// How many tokens its window may hold before it sums them up by itself, in the middle of a turn too.
    pub compact_at: Option<u64>,
    /// It may sum them up beside its answer.
    pub compacts_beside: bool,
    /// What it reads only when it starts, as it was then. One that is to work on anything else is another process.
    pub stamp: String,
}

impl Session {
    /// The model to ask for. `default` is Boite's word for the one of the person's own configuration.
    pub fn asked_model(&self) -> Option<&str> {
        self.model.as_deref().filter(|model| *model != "default")
    }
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
