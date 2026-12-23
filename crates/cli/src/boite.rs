//! A command at work, and what it answers.

use crate::args::Args;
use anyhow::{Context, Result, anyhow, bail};
use api::{Method, ThreadId};
use client::Client;
use serde::Serialize;
use serde_json::{Value, json};

/// What a command answers: lines to read, or with `--json` the value they were made from.
pub struct Said {
    pub output: String,
    pub errors: String,
    /// What this process ends with.
    pub code: i32,
    pub value: Value,
}

impl Said {
    pub fn new(lines: impl IntoIterator<Item = String>, value: &impl Serialize) -> Result<Self> {
        let output = lines.into_iter().map(|line| line + "\n").collect();
        Ok(Self { output, errors: String::new(), code: 0, value: serde_json::to_value(value)? })
    }

    /// The answer is that something is wrong: it is printed whole, and the command ends as one that failed.
    pub fn failed(self) -> Self {
        Self { code: 1, ..self }
    }
}

/// A command at work: what was typed after its words, and the core it speaks to.
pub struct Boite {
    pub args: Args,
    pub client: Client,
    /// The conversation it speaks for, when an agent runs it.
    pub agent: Option<ThreadId>,
}

impl Boite {
    pub async fn call<M: Method>(&self, params: M::Params) -> Result<M::Answer> {
        self.client.call::<M>(&params).await.map_err(|problem| anyhow!(problem.message))
    }

    /// The conversation a command is about when it names none: that of the agent, or the one the owner gave.
    pub fn thread(&self) -> Result<ThreadId> {
        match self.args.value("--thread")? {
            Some(given) if self.agent.is_some_and(|own| own != given) => {
                bail!("an agent speaks for its own thread only")
            }
            given => given.or(self.agent).context("not inside a Boite thread: pass --thread <id>"),
        }
    }

    /// The word at a place, or what is missing there.
    pub fn word(&self, index: usize, what: &str) -> Result<&str> {
        self.args.words.get(index).map(String::as_str).with_context(|| format!("this needs {what}"))
    }

    /// Every word from a place on, for a text typed without quotes.
    pub fn rest(&self, index: usize, what: &str) -> Result<String> {
        self.word(index, what).map(|_| self.args.words[index..].join(" "))
    }

    /// The conversation that its first word names.
    pub fn named_thread(&self) -> Result<ThreadId> {
        self.word(0, "a thread id: boite threads lists them")?.parse().map_err(anyhow::Error::msg)
    }

    /// The name of what it asks for, so that asking twice does it once: the one that was typed, or a new one.
    pub fn request_id(&self) -> String {
        let given = self.args.text("--request-id").map(str::to_string);
        given.unwrap_or_else(|| String::from_utf8_lossy(&api::random::<24>("req_")).into())
    }

    pub fn no_more_than(&self, count: usize) -> Result<()> {
        self.args.words.get(count).map_or(Ok(()), |word| bail!("what is {word:?} for?"))
    }
}

/// The word that a value of a few is on the wire.
pub fn word(value: &impl Serialize) -> String {
    json!(value).as_str().unwrap_or_default().into()
}
