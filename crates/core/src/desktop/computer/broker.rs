//! The program that acts, as OpenAI made it. Those of macOS and of Windows [speak](Speaks) in their own ways, a message
//! on each line, and all the rest is the same.

use super::{answers::Answer, codex::Codex, sky::Sky};
use crate::{
    App,
    asks::own::{Own, Said},
    plugins, token,
    words::keep_end,
};
use anyhow::Result as Tried;
use api::{ThreadId, Time};
use bytes::BytesMut;
use host::{
    Child, Host, Output, Spec,
    computer::{Found, Parts},
};
use serde_json::{Map, Value, json};
use std::{collections::VecDeque, fs, mem::take, path::PathBuf, time::Duration};
use tokio::time::{Instant, timeout, timeout_at};

/// How long it has to be ready, to do what it was told, cards and all, and to give the mouse back.
const READY: Duration = Duration::from_secs(45);
const CALL: Duration = Duration::from_secs(10 * 60);
const REST: Duration = Duration::from_secs(3);
/// How long a card waits for the person.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// The most it says in one line, where each picture is one text.
const LONGEST: usize = 256 << 20;

/// How a broker talks: what it is told goes to `out`.
pub trait Speaks: Send {
    fn begin(&mut self, out: &mut String);
    fn call(&mut self, out: &mut String, tool: &str, arguments: Map<String, Value>);
    /// It lets go of the mouse and the keyboard, until the next command.
    fn rest(&mut self, out: &mut String);
    fn answer(&mut self, out: &mut String, ask: &Value, is_allowed: bool);
    /// Reads a line. The error is why it cannot go on.
    fn hear(&mut self, out: &mut String, line: &str) -> Result<Option<Heard>, String>;
}

/// What it says that somebody waits for.
pub enum Heard {
    Ready,
    Done(Result<Answer, String>),
    Rested(Result<(), String>),
    /// It has to know whether it may use a program.
    Asks(Asks),
}

pub struct Asks {
    /// Its own name for the question.
    pub id: Value,
    pub message: Option<String>,
    pub title: Option<String>,
    pub params: Value,
}

pub struct Broker {
    pub started_at: Time,
    /// How many commands it did.
    pub calls: u64,
    /// Why it takes no more.
    pub end: Option<String>,
    is_ready: bool,
    child: Child,
    /// Its own folder, which goes with it.
    folder: PathBuf,
    speaks: Box<dyn Speaks>,
    said: BytesMut,
    /// How much of it has no end of a line: a picture comes in many pieces.
    searched: usize,
    complaint: String,
    /// It has the mouse and the keyboard.
    is_used: bool,
    /// Why it did not let go of them the last time.
    unrested: Option<String>,
}

impl Broker {
    /// Starts it. It takes no command before it is [ready](Self::ready).
    pub async fn launch(app: &'static App, found: &Found) -> Tried<Self> {
        // The next core deletes what it finds there of a core that crashed.
        let folder = super::super::folder(app, &token::id::<12>("cu"));
        host::private_folder(&folder)?;
        let (spec, mut speaks): (Spec, Box<dyn Speaks>) = match &found.parts {
            Parts::Macos { codex, app: its, client, home } => {
                let (spec, codex) = Codex::new(&folder, codex, its, client, home.as_deref())?;
                (spec, Box::new(codex))
            }
            Parts::Windows { package, helper, codex } => {
                let bun = plugins::bun(app).await.map_err(crate::error::Error::into_anyhow)?;
                (Sky::launch(&folder, bun, [package, helper, codex])?, Box::new(Sky::default()))
            }
        };
        let mut out = String::new();
        speaks.begin(&mut out);
        let mut child = app.host.spawn(Host::new_child()?, spec);
        child.write(out);
        let (started_at, calls, end) = (Time::now(), 0, None);
        let (is_ready, said, searched, complaint, is_used, unrested) = Default::default();
        Ok(Self {
            started_at,
            calls,
            end,
            is_ready,
            child,
            folder,
            speaks,
            said,
            searched,
            complaint,
            is_used,
            unrested,
        })
    }

    pub async fn ready(&mut self) -> Result<(), String> {
        let limit = Instant::now() + READY;
        while !self.is_ready {
            self.is_ready = matches!(self.next(limit, "its first question").await?, Heard::Ready);
        }
        Ok(())
    }

    pub fn is_ready(&self) -> bool {
        self.is_ready
    }

    pub fn is_used(&self) -> bool {
        self.is_used
    }

    /// The next thing it says. An error is the end of it, for what it says later could still act on the screen.
    async fn next(&mut self, limit: Instant, what: &str) -> Result<Heard, String> {
        let heard = match timeout_at(limit, self.hear()).await {
            Ok(heard) => heard,
            Err(_) => Err(format!("the broker did not answer {what} in time")),
        };
        heard.inspect_err(|why| self.end = Some(why.clone()))
    }

    async fn hear(&mut self) -> Result<Heard, String> {
        loop {
            if let Some(end) = self.said[self.searched..].iter().position(|byte| *byte == b'\n') {
                let line = self.said.split_to(take(&mut self.searched) + end + 1);
                let (line, mut out) = (String::from_utf8_lossy(&line), String::new());
                let heard = if line.trim().is_empty() { Ok(None) } else { self.speaks.hear(&mut out, line.trim()) };
                self.tell(out);
                match heard? {
                    Some(heard) => return Ok(heard),
                    None => continue,
                }
            }
            self.searched = self.said.len();
            self.read().await?;
        }
    }

    async fn read(&mut self) -> Result<(), String> {
        match self.child.next().await {
            Output::Started { .. } => {}
            Output::Wrote { at, bytes, .. } => {
                self.child.ack(at + bytes.len() as u64);
                self.said.extend_from_slice(&bytes);
                if self.said.len() > LONGEST {
                    return Err("the broker said more than 256 MB at once".into());
                }
            }
            Output::Errors(bytes) => {
                self.complaint += &String::from_utf8_lossy(&bytes);
                keep_end(&mut self.complaint, 2000);
            }
            Output::Exited(exit) => {
                let how = exit.code.map_or_else(|| "a signal".into(), |code| format!("code {code}"));
                let last = self.complaint.trim().lines().last().map(|line| format!(": {line}"));
                return Err(format!("the broker ended with {how}{}", last.unwrap_or_default()));
            }
            Output::Lost(why) => return Err(format!("the broker could not run: {why}")),
        }
        Ok(())
    }

    /// Hears it while nothing is asked of it, and gives why it ended.
    pub async fn over(&mut self) -> String {
        loop {
            match self.hear().await {
                Ok(Heard::Asks(Asks { id, .. })) => self.answer(&id, false),
                Ok(_) => {}
                Err(why) => {
                    self.end = Some(why.clone());
                    return why;
                }
            }
        }
    }

    fn tell(&mut self, words: String) {
        if !words.is_empty() {
            self.child.write(words);
        }
    }

    fn answer(&mut self, ask: &Value, is_allowed: bool) {
        let mut out = String::new();
        self.speaks.answer(&mut out, ask, is_allowed);
        self.tell(out);
    }

    /// Has it do one thing, and counts the cards it took.
    pub async fn call(
        &mut self,
        app: &'static App,
        thread: ThreadId,
        tool: &str,
        arguments: Map<String, Value>,
        cards: &mut u32,
    ) -> Result<Answer, String> {
        if self.unrested.is_some() {
            // Once more, before anything else acts on the screen.
            self.is_used = true;
            self.rest().await;
            if let Some(why) = self.unrested.take() {
                self.end = Some(why.clone());
                return Err(why);
            }
        }
        self.is_used = true;
        let mut out = String::new();
        self.speaks.call(&mut out, tool, arguments);
        self.tell(out);
        let limit = Instant::now() + CALL;
        let (mut asked, mut refusal) = (VecDeque::<(Value, Own)>::new(), None);
        loop {
            let first = async {
                match asked.front_mut() {
                    Some((_, card)) => card.answer().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                said = first => {
                    if let Some((ask, _)) = asked.pop_front() {
                        self.answer(&ask, matches!(said, Said::Allowed));
                    }
                    refusal = refusal.or(refused(said));
                }
                heard = self.next(limit, tool) => match heard? {
                    Heard::Asks(asks) => {
                        *cards += 1;
                        let id = asks.id.clone();
                        match card(app, thread, asks) {
                            Ok(card) => asked.push_back((id, card)),
                            Err(why) => {
                                self.answer(&id, false);
                                refusal = refusal.or(Some(why));
                            }
                        }
                    }
                    Heard::Done(done) => {
                        self.calls += 1;
                        return refusal.map_or(done, Err);
                    }
                    Heard::Ready | Heard::Rested(_) => {}
                }
            }
        }
    }

    /// The person has the mouse and the keyboard back.
    pub async fn rest(&mut self) {
        if !self.is_used || self.end.is_some() {
            return;
        }
        self.is_used = false;
        let mut out = String::new();
        self.speaks.rest(&mut out);
        self.tell(out);
        let limit = Instant::now() + REST;
        self.unrested = loop {
            match timeout_at(limit, self.hear()).await {
                Ok(Ok(Heard::Rested(done))) => break done.err(),
                Ok(Ok(_)) => {}
                Ok(Err(why)) => {
                    self.end = Some(why);
                    break None;
                }
                Err(_) => break Some("it did not answer within 3 s".into()),
            }
        }
        .map(|why| format!("the broker did not end its last turn: {why}"));
    }

    async fn has_ended(&mut self) -> bool {
        let ended = async { while !matches!(self.child.next().await, Output::Exited(_) | Output::Lost(_)) {} };
        timeout(REST, ended).await.is_ok()
    }

    /// Ends it, and deletes what it had.
    pub async fn close(mut self) {
        self.rest().await;
        // It ends what it started once nobody talks to it.
        self.child.close_input();
        if self.end.is_some() || !self.is_ready || !self.has_ended().await {
            self.child.kill(Duration::from_secs(1));
            self.has_ended().await;
        }
        self.child.forget();
        let _ = fs::remove_dir_all(self.folder);
    }
}

/// Asks a person whether it may use a program.
fn card(app: &'static App, thread: ThreadId, Asks { message, title, params, .. }: Asks) -> Result<Own, String> {
    let message = message.unwrap_or_else(|| "Allow Codex Computer Use to use this app?".into());
    let input = json!({ "message": message, "tool_title": title, "tool_params": params });
    let about = "Codex Computer Use asks to use an app for this conversation until its desktop stops";
    let card = Own::ask(app, thread, "mcp:computer-use", input, about, PATIENCE);
    let nobody =
        "Codex Computer Use asked to use an app, and no turn of this conversation runs to show the approval card on";
    card.map_err(|error| error.problem().message)?.ok_or_else(|| nobody.into())
}

/// Why it may not.
fn refused(said: Said) -> Option<String> {
    match said {
        Said::Allowed => None,
        Said::Declined => Some("the owner declined the approval card".into()),
        Said::Nothing => Some("no one answered the approval card within 5 min".into()),
    }
}
