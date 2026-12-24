//! What an agent starts with.

use api::{
    context::ContextMode,
    threads::{self, PermissionMode},
};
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
    pub called: String,
    /// What its provider's file says it does in a way of its own.
    pub quirks: Vec<String>,
    /// The version of that, for an agent that is started otherwise from one on, and once it is known.
    pub release: Option<String>,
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
    /// What to call the conversation, when it begins and its agent lets Boite name it.
    pub name: Option<String>,
    /// The folder such an agent writes this conversation in, and the one for [what it starts with](Launch::files).
    pub kept: Option<String>,
    pub additions: String,
    /// Who serves the model, where its name alone does not tell.
    pub vendor: Option<String>,
    /// Of the files the agent reads only as it starts. Another one once they are not the same any more.
    pub edition: Option<String>,
    /// When it makes its conversation shorter by itself, where Boite says so.
    pub compaction: Option<Compaction>,
    /// What runs the hooks of the person in an agent that has none of its own.
    pub bridges: Vec<Bridge>,
    /// The address at which the core asks the model for an agent that has no key.
    pub relay: Option<String>,
    /// How full its window was when the last process ended, for an agent that repeats old counts or says none after a
    /// summary.
    pub measured: Option<threads::Context>,
    /// It is a person who goes on with this conversation, and who wants to be told what they might say next.
    pub suggests: bool,
    /// It says in a few words what its calls are for.
    pub sums_up: bool,
    /// The name of its conversation, for an agent that would ask a model for one. It is only told when it begins one.
    pub title: String,
    /// The instruction files that it would read twice, being in a copy of the folder that they are in.
    pub repeated: Vec<String>,
    /// It can have Boite show a picture that is outside of its folder, and is told of one that nobody would see.
    pub attaches: bool,
    /// It was asked to say little while it works.
    pub is_brief: bool,
    /// Why the model that was [wanted first](crate::Protocol::lacks_model) did not answer. The one it runs in its place
    /// has to be one it lists.
    pub instead: Option<String>,
    /// It works for somebody who is not at this machine: it is [held in](crate::protected).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protected: Option<Protected>,
}

/// The rules of the person for a conversation that is full.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Compaction {
    /// How full it gets.
    pub tokens: Option<u64>,
    /// The summary is made while the agent works on.
    pub background: bool,
    /// How full the window is when that begins, in percent, for an agent that is told so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<u8>,
    /// What the person wants a summary to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

impl Compaction {
    /// The rules as an addition of Boite to an agent reads them. The rest are the choices of Boite: when the copy that
    /// is summed up is taken, how much may come after it, and how often and how long that is tried.
    pub fn told(&self) -> Value {
        let ratios = serde_json::json!({ "startRatio": 0.8, "minTokens": 64_000, "tailTokens": 30_000,
            "tailShare": 0.25, "maxFailures": 2, "timeoutMs": 300_000 });
        let mut told = serde_json::json!({ "tokens": self.tokens, "background": self.background, "ratios": ratios });
        if let Some(summary) = &self.summary {
            told["instructions"] = summary.clone().into();
        }
        told
    }
}

impl Session {
    /// Whether its [context](Self::context) goes without a part of what the person set up.
    pub fn lacks(&self, part: impl Fn(&ContextMode) -> bool) -> bool {
        self.context.as_ref().is_some_and(|context| !part(context))
    }

    /// Whether copies of its conversation are compacted beside its work.
    pub fn has_copies(&self) -> bool {
        self.compaction.as_ref().is_some_and(|rules| rules.background)
    }

    /// The same without what only counts when a process starts: two that are equal then can use the same one.
    pub fn running(self) -> Self {
        let Self { name, resume, resume_at, title, repeated, measured, .. } = Self::default();
        Self { name, resume, resume_at, title, repeated, measured, ..self }
    }

    /// How many tokens its window may hold before it sums them up by itself, in the middle of a turn too.
    pub fn limit(&self) -> Option<u64> {
        self.compaction.as_ref().and_then(|rules| rules.tokens)
    }

    /// What the person wants a summary of the conversation to keep.
    pub fn focus(&self) -> Option<&str> {
        self.compaction.as_ref().and_then(|rules| rules.summary.as_deref())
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

/// A module that runs the hooks which `rules` lists, as another agent would.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bridge {
    pub name: String,
    pub module: String,
    pub rules: String,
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
    /// What has to be there first, by its path.
    pub files: Vec<(String, String)>,
}

/// Variables to set, or to remove with `None`.
pub type Env = Vec<(String, Option<String>)>;
