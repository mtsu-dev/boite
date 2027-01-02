//! Claude Code, over the `stream-json` lines and the control requests its own SDK speaks.
//!
//! What it starts with is in [`launch`], what it has to confirm then in [`limit`], and how it changes on the way in
//! [`changes`]. What it writes is read in [`stream`], the answer of its model in [`message`], what it says of itself in [`notices`], what it asks a person in
//! [`asks`], why it failed in [`failure`], what it may do before its files are copied in [`gate`]. Where a turn can go on in a compacted copy is in [`steps`], by the [`size`] it has.
//!
//! Every prompt carries a uuid, and the program says when it takes each one up. A steer that comes too late for the
//! running answer gets one of its own, so a turn ends with the first result that leaves no prompt waiting.

mod asks;
mod changes;
mod choices;
mod failure;
mod gate;
mod hooks;
mod jobs;
mod launch;
mod limit;
mod message;
mod models;
mod notices;
mod past;
pub mod protected;
mod room;
mod size;
mod splice;
mod steps;
mod stream;

use crate::{Background, Codec, Command, Event, Out, Outcome, Prompt, Session, Stand, read::string, uuid, written};
use api::{
    logs::Level,
    messages::Tool,
    threads::{PermissionMode, Phase},
    turns::Usage,
};
use changes::{Awaited, Change};
use choices::mode;
pub use choices::name;
pub use launch::launch;
use limit::Limit;
pub use models::{canonical, start};
pub use past::File;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json, value::RawValue};
pub use splice::since;
use std::{collections::BTreeMap, mem::take, time::Duration};

/// An effort that is a word in the prompt rather than an option.
const ULTRATHINK: &str = "ultrathink";
/// How long it has to say that it began. It waits a third of that for a server of tools that never answers.
const BEGINS: Duration = Duration::from_secs(90);

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Claude {
    /// What the thread wants. The program leaves plan mode by itself, so it is told again before a prompt.
    mode: PermissionMode,
    running_mode: String,
    ultrathink: bool,
    session: Option<String>,
    /// The model it was told to use, and the one that it uses, under its full name.
    asked: Option<String>,
    model: Option<String>,
    /// It uses another one since the first refused something.
    is_elsewhere: bool,
    /// It was to go back to a place in its conversation, and has not said anything since.
    is_cut: bool,
    /// How full the window was at the last request, and how large it is.
    tokens: u64,
    window: Option<u64>,
    /// How large it is at most, as the gateway that serves the model says.
    most: Option<u64>,
    turn: Option<Turn>,
    message: message::Message,
    asks: BTreeMap<String, asks::Asked>,
    background: Vec<Background>,
    /// What a summary has to keep.
    focus: Option<String>,
    /// Copies of its conversation are compacted while it works, and take the place of it.
    has_copies: bool,
    /// What it asked to be woken with, which the core knows too.
    wakes: Vec<String>,
    jobs: jobs::Jobs,
    limit: Option<Limit>,
    /// What it answers before its next prompt, by the names of the requests.
    awaited: BTreeMap<String, Awaited>,
    /// What it was asked to change while it worked, by the names of the requests.
    changes: BTreeMap<String, Change>,
    /// It does not sum up where it was asked to.
    is_unfit: bool,
    /// It did not take what it was asked to change to.
    is_spent: bool,
    /// It does not know `background_tasks`, so Boite does not ask again on this process.
    no_background: bool,
    /// Maps Claude task ids to their `tool_use_id` across foreground `task_started` and later `background_tasks_changed`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    task_tools: BTreeMap<String, String>,
    /// How it ended while its first prompt waited for that.
    last_word: Option<Value>,
    /// What its models did for the conversation up to its last result, by their names, as that result says.
    #[serde(skip_serializing_if = "Value::is_null")]
    told: Value,
    /// It runs our hook before each call that may change a file. One that an older Boite started does not.
    asks_first: bool,
    /// The calls that wait for the copy of the files, while it is made.
    gate: Option<Vec<String>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Turn {
    /// Prompts it has not taken up yet.
    waiting: Vec<String>,
    /// Steers among `waiting` that want the turn as soon as possible.
    steers: Vec<String>,
    /// A message waits in the composer for this turn once it is between two requests.
    queued: bool,
    /// The thread waits on a person outside the codec (e.g. root request, secret or window consent).
    external_ask: bool,
    /// Monotonic counter so each foreground command gets a distinct wait deadline key.
    room_seq: u64,
    /// A single foreground command that may be moved to the background for a waiting message.
    foreground: Option<room::Foreground>,
    /// The messages of those that were added to the turn.
    added: BTreeMap<String, i64>,
    /// It is answering one.
    busy: bool,
    interrupted: bool,
    calls: BTreeMap<String, Tool>,
    usage: Usage,
    /// Some count in it cannot be one, so nobody knows what it used.
    is_off: bool,
    progress: Option<(Phase, Option<String>)>,
    /// What the API refused last.
    refused: Option<failure::Refused>,
    limits: failure::Limits,
    /// The answers that a model declined to give, which another one may take over.
    declined: Vec<String>,
    /// The last thing its session keeps of this turn.
    last: Option<String>,
    /// It waits for the core, between two requests.
    held: Option<steps::Held>,
    /// It ends here, and goes on in a copy.
    swaps: bool,
}

impl Turn {
    /// Its session keeps this line, and another process can go back to it.
    fn keeps(&mut self, line: &Value) {
        self.last = string(&line["uuid"]).or(self.last.take());
    }

    fn wants_room(&self) -> bool {
        !self.steers.is_empty() || self.queued
    }
}

impl Claude {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let mut asked = json!({
            "subtype": "initialize",
            "appendSystemPrompt": session.instructions,
            // What changes from one day or folder to the next goes in a message, so the prompt stays in the cache.
            "excludeDynamicSections": true,
            // Where its own check of an action cannot run, a person decides instead of nobody.
            "askWhenAutoModeCannotCheck": true,
            "hooks": hooks::OURS.iter().map(|hook| hook.asked()).collect::<Map<_, _>>(),
        });
        // Boite names its conversations itself: with a title, the program asks no model for one. It writes it in a file
        // for as long as it runs, so that of a private one says nothing.
        if session.resume.is_none() {
            let title = Some(&*session.title).filter(|title| !title.is_empty() && !session.private);
            asked["title"] = title.unwrap_or("Boite").into();
        }
        if session.suggests {
            asked["promptSuggestions"] = true.into();
        }
        if session.mochi {
            asked["skills"] = json!([]);
        }
        request(out, &asked);
        let mut awaited = BTreeMap::new();
        let limit = match Limit::of(session) {
            Some(Ok(limit)) => {
                awaited.insert(request(out, &limit::question()), Awaited::Limit);
                Some(limit)
            }
            Some(Err(why)) => {
                out.event(Event::Warning(why));
                None
            }
            None => None,
        };
        Self {
            limit,
            awaited,
            mode: session.permission_mode,
            running_mode: mode(session.permission_mode).into(),
            ultrathink: session.effort.as_deref() == Some(ULTRATHINK),
            asked: session.asked_model().map(String::from),
            most: session.window,
            is_cut: session.resume_at.is_some(),
            focus: session.focus().map(String::from),
            has_copies: session.has_copies(),
            asks_first: true,
            ..Self::default()
        }
    }

    fn prompt(&mut self, prompt: Prompt, wants_room: bool, out: &mut Out) {
        self.settle_mode(out);
        if take(&mut self.is_elsewhere) {
            request(out, &json!({ "subtype": "set_model", "model": self.asked.as_deref().map(name) }));
        }
        let added = prompt.added;
        let (mut text, images) = prompt.split();
        if self.ultrathink {
            text = format!("{text} {ULTRATHINK}");
        }
        let mut content = vec![json!({ "type": "text", "text": text })];
        content.extend(images.into_iter().map(|(mime_type, data)| {
            json!({ "type": "image", "source": { "type": "base64", "media_type": mime_type, "data": data } })
        }));
        let id = uuid('4');
        out.send(&json!({ "type": "user", "uuid": id, "session_id": "", "parent_tool_use_id": null,
            "message": { "role": "user", "content": content } }));
        let turn = self.turn.get_or_insert_default();
        turn.added.extend(added.map(|message| (id.clone(), message)));
        turn.waiting.push(id.clone());
        if wants_room {
            turn.steers.push(id);
            self.ask_room(out);
        }
    }

    fn swaps(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.swaps)
    }

    fn progress(&mut self, phase: Phase, detail: Option<String>, out: &mut Out) {
        let Some(turn) = &mut self.turn else { return };
        turn.progress = Some((phase, detail.clone()));
        // The same again shows that it goes on.
        out.event(Event::Progress { phase, detail });
    }

    fn end(&mut self, outcome: Outcome, out: &mut Out) {
        if let Some(turn) = self.turn.take() {
            self.asks.clear();
            if let Some(waiting) = &mut self.gate {
                waiting.clear();
            }
            self.task_tools.retain(|id, _| self.background.iter().any(|task| task.id == *id));
            // Nobody knows what it may do from here on.
            self.is_spent |= self.is_changing_mode();
            if turn.is_off {
                out.event(Event::Log(Level::Warn, "claude: a count of this turn cannot be one: none is kept".into()));
            } else {
                out.event(Event::Usage(turn.usage));
            }
            out.event(Event::Done(outcome));
        }
    }
}

impl Codec for Claude {
    fn line(&mut self, line: &str, out: &mut Out) {
        // Anything else is the noise of a hook or a wrapper.
        if let Ok(line) = api::json::read(line) {
            self.read(&line, out);
        }
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Prompt(prompt) => self.prompt(prompt, false, out),
            Command::Steer(prompt) => {
                let wants_room = prompt.is_user;
                self.prompt(prompt, wants_room, out);
            }
            Command::Compact => self.prompt(Prompt { text: "/compact".into(), ..Prompt::default() }, false, out),
            Command::Interrupt => {
                if let Some(turn) = &mut self.turn {
                    turn.interrupted = true;
                    turn.foreground = None;
                    turn.queued = false;
                    request(out, &json!({ "subtype": "interrupt", "cancel_queued": true }));
                }
                self.leaves(false, out);
            }
            Command::Answer { ask, reply } => self.answer(&ask, reply, out),
        }
    }

    /// Until the hooks of its start have run it holds back every request, and has no conversation to lose either.
    fn hears(&self) -> bool {
        self.session.is_some()
    }

    fn adapt(&mut self, from: &Session, to: &Session, out: &mut Out) -> bool {
        self.moves(from, to, out)
    }

    fn is_fit(&self) -> Option<bool> {
        if self.is_unfit || self.is_spent { Some(false) } else { self.awaited.is_empty().then_some(true) }
    }

    /// It says what the API refused before the line that ends the turn, and may die between the two. That line can also be
    /// lost with it on Windows, when it has no such conversation: its complaint says the same. One that began has it.
    fn dies(&mut self, complaint: &str, out: &mut Out) {
        if let Some(line) = self.last_word.take() {
            self.result(&line, out);
        }
        let lost = complaint.lines().find(|said| self.session.is_none() && said.starts_with(failure::LOST));
        if let Some(Turn { refused, limits, .. }) = &self.turn
            && (refused.is_some() || lost.is_some())
        {
            let model = self.asked.as_deref().unwrap_or_default();
            let outcome = failure::outcome(refused.as_ref(), &json!({ "result": lost }), limits, model);
            self.end(outcome, out);
        }
    }

    /// One that sums up its conversation first has begun, however long that takes.
    fn unanswered(&self) -> Option<(String, Duration)> {
        let phase = self.turn.as_ref().and_then(|turn| turn.progress.as_ref());
        let sums_up = matches!(phase, Some((Phase::Compacting, _)));
        if self.is_fit().is_none() || !self.hears() {
            return (!sums_up).then(|| ("Claude Code did not start".into(), BEGINS));
        }
        self.is_changing_mode()
            .then(|| (format!("Claude Code did not change to {}", mode(self.mode)), changes::PATIENCE))
    }

    fn retune(&mut self, from: &Session, to: &Session, out: &mut Out) {
        self.turns_to(from, to, out);
    }

    fn allow(&mut self, mode: PermissionMode, out: &mut Out) -> bool {
        self.mode = mode;
        self.settle_mode(out);
        true
    }

    fn is_spent(&self) -> bool {
        self.is_spent
    }

    fn considers(&self) -> bool {
        self.is_changing_mode()
    }

    fn may_wake(&self) -> bool {
        self.jobs.is_unsure
    }

    /// Past 20 pictures in a conversation, one that is longer than this has every request of it refused.
    fn widest(&self) -> Option<u32> {
        Some(2000)
    }

    /// It goes on without an answer, but another one has the turn from here on.
    fn late(&mut self, out: &mut Out) -> bool {
        self.hears() && self.is_fit().is_some() && self.gives_up_mode(out)
    }

    fn asks_first(&self) -> bool {
        self.asks_first
    }

    fn holds_calls(&mut self) {
        self.gate.get_or_insert_default();
        if let Some(turn) = &mut self.turn {
            turn.foreground = None;
        }
    }

    fn is_holding(&self) -> bool {
        self.gate.is_some()
    }

    fn frees_calls(&mut self, out: &mut Out) {
        let live = self.turn.as_ref().is_some_and(|turn| !turn.interrupted && !turn.swaps && turn.held.is_none());
        if live {
            self.opens(out);
        } else {
            self.gate = None;
        }
        self.check_room(out);
    }

    fn says_taken(&self) -> bool {
        true
    }

    fn lets_in(&self) -> bool {
        true
    }

    fn is_between(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.held.as_ref().is_some_and(steps::Held::is_between))
    }

    fn stands(&self) -> Option<Stand> {
        self.stand()
    }

    fn goes_on(&mut self, in_copy: bool, out: &mut Out) {
        self.leaves(in_copy, out);
    }

    /// Of its calls that just ended, the results may still come, or a single foreground command runs past its grace.
    fn waits(&self) -> Option<Duration> {
        let is_held = self.turn.as_ref().is_some_and(|turn| turn.held.as_ref().is_some_and(steps::Held::is_for_copy));
        if is_held && self.stand().is_none() {
            return Some(steps::COMES);
        }
        self.room_waits()
    }

    fn wait_kind(&self) -> u64 {
        let is_held = self.turn.as_ref().is_some_and(|turn| turn.held.as_ref().is_some_and(steps::Held::is_for_copy));
        if is_held && self.stand().is_none() {
            return 1;
        }
        self.room_wait_kind()
    }

    fn woken(&mut self, out: &mut Out) {
        let is_held = self.turn.as_ref().is_some_and(|turn| turn.held.as_ref().is_some_and(steps::Held::is_for_copy));
        if is_held && self.stand().is_none() {
            self.leaves(false, out);
        } else {
            self.room_woken(out);
        }
    }

    fn makes_room(&mut self, waiting: bool, asked: bool, out: &mut Out) {
        self.set_queued_room(waiting, asked, out);
    }

    /// It guesses the next prompt after the result of a turn, and no line of it says what that took.
    fn bills(&self) -> Option<&str> {
        self.session.as_deref().filter(|_| self.turn.is_none() && self.told.is_object())
    }

    fn billed(&mut self, tally: &Value, out: &mut Out) {
        out.events.extend(stream::since(&self.told, &tally["modelUsage"]).map(Event::Late));
        // Whoever reads that again after a crash counts nothing twice.
        self.told = tally["modelUsage"].clone();
    }

    fn save(&self) -> Box<RawValue> {
        written(self)
    }
}

/// Asks it something, and gives the name that its answer will have.
fn request(out: &mut Out, request: &Value) -> String {
    let id = uuid('4');
    out.send(&json!({ "type": "control_request", "request_id": id, "request": request }));
    id
}

#[cfg(test)]
mod tests;
