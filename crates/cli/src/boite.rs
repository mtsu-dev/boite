//! A command at work, and what it answers.

use crate::{args::Args, usage};
use anyhow::{Context, Error, Result, anyhow, bail};
use api::{Method, Problem, ThreadId, core::Principal};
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
        Self::of(&mut lines.into_iter(), api::to_value(value))
    }

    /// What is the same for every command, so that the program holds it once.
    fn of(lines: &mut dyn Iterator<Item = String>, value: serde_json::Result<Value>) -> Result<Self> {
        let output = lines.map(|line| line + "\n").collect();
        Ok(Self { output, errors: String::new(), code: 0, value: value? })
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
    /// The words that called it.
    pub called: String,
    /// Who the core takes it for.
    pub principal: Principal,
    /// The conversation it speaks for, when an agent runs it.
    pub agent: Option<ThreadId>,
    /// The same, or the one its owner named.
    pub thread: Option<ThreadId>,
}

impl Boite {
    pub async fn call<M: Method>(&self, params: M::Params) -> Result<M::Answer> {
        self.ask::<M>(&params).await.map_err(refused)
    }

    /// The same for whoever does something else when the core says no.
    pub fn ask<M: Method>(&self, params: &M::Params) -> impl Future<Output = Result<M::Answer, Problem>> {
        self.client.call::<M>(params)
    }

    /// A method of which this command reads only a part, or prints all.
    pub async fn raw(&self, method: &str, params: Value) -> Result<Value> {
        self.client.raw(method, &params).await.map_err(refused)
    }

    pub fn is_owner(&self) -> bool {
        self.agent.is_none()
    }

    /// The conversation a command is about when it names none.
    pub fn thread(&self) -> Result<ThreadId> {
        self.thread.with_context(|| no_thread(&self.args, &self.called))
    }

    pub fn owner_only(&self, what: &str) -> Result<()> {
        if self.is_owner() { Ok(()) } else { bail!("{what} is the owner's; ask the user") }
    }

    /// The word at a place, or what is missing there.
    pub fn word(&self, index: usize, what: &str) -> Result<&str> {
        match self.args.words.get(index) {
            Some(word) if !word.trim().is_empty() => Ok(word),
            _ => usage!("{} needs {what}", self.called),
        }
    }

    /// Every word from a place on, for a text typed without quotes.
    pub fn rest(&self, index: usize, what: &str) -> Result<String> {
        self.word(index, what).map(|_| self.args.words[index..].join(" "))
    }

    /// The same, for a command with a sentence of its own when there is none.
    pub fn text(&self, index: usize, missing: &str) -> Result<String> {
        let text = self.args.words.get(index..).unwrap_or_default().join(" ");
        if text.trim().is_empty() {
            usage!("{missing}");
        }
        Ok(text)
    }

    /// The conversation that its first word names.
    pub fn named_thread(&self) -> Result<ThreadId> {
        self.word(0, "a thread id (boite threads lists them)")?.parse().map_err(Error::msg)
    }

    /// The name of what it asks for, so that asking twice does it once: the one that was typed, or a new one.
    pub fn request_id(&self) -> String {
        let given = self.args.text("--request-id").map(str::to_string);
        given.unwrap_or_else(|| String::from_utf8_lossy(&api::random::<24>("req_")).into())
    }

    pub fn no_more_than(&self, count: usize) -> Result<()> {
        match self.args.words.get(count) {
            Some(word) => usage!("{} does not take {word:?}", self.called),
            None => Ok(()),
        }
    }
}

/// What the core says no with.
pub fn refused(problem: Problem) -> Error {
    anyhow!(problem.message)
}

pub fn no_thread(args: &Args, called: &str) -> String {
    match args.has("--core") {
        true => format!("pass --thread <id> with --core for {}", family(called)),
        false => "not inside a Boite thread (BOITE_THREAD_ID is not set); pass --thread <id>".into(),
    }
}

pub fn family(called: &str) -> &str {
    called.split(' ').next().unwrap_or_default()
}

/// The word that a value of a few is on the wire.
pub fn word(value: &impl Serialize) -> String {
    json!(value).as_str().unwrap_or_default().into()
}
