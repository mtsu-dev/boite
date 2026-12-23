//! Claude Code, over the `stream-json` lines and the control requests its own SDK speaks.
//!
//! What it starts with is in [`launch`], and what it has to confirm then in [`limit`]. What it writes is read in
//! [`stream`], the answer of its model in [`message`], what it says of itself in [`notices`], what it asks a person in
//! [`asks`], why it failed in [`failure`].
//!
//! Every prompt carries a uuid, and the program says when it takes each one up. A steer that comes too late for the
//! running answer gets one of its own, so a turn ends with the first result that leaves no prompt waiting.

mod asks;
mod choices;
mod failure;
mod hooks;
mod launch;
mod limit;
mod message;
mod models;
mod notices;
mod past;
mod pictures;
pub mod protected;
mod stream;

use crate::{Background, Codec, Command, Event, Out, Outcome, Prompt, Session, uuid};
use api::{
    messages::Tool,
    threads::{PermissionMode, Phase},
    turns::Usage,
};
use choices::{fast, level, mode, name};
pub use launch::launch;
use limit::{Awaited, Limit};
pub use models::start;
pub use past::File;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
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
    turn: Option<Turn>,
    message: message::Message,
    asks: BTreeMap<String, asks::Asked>,
    background: Vec<Background>,
    /// What a summary has to keep.
    focus: Option<String>,
    /// The folder that its answers may show pictures from.
    pictures_from: Option<String>,
    /// What it asked to be woken with, which the core knows too.
    wakes: Vec<String>,
    limit: Option<Limit>,
    /// What it answers before its next prompt, by the names of the requests.
    awaited: BTreeMap<String, Awaited>,
    /// It cannot be what it was asked to be.
    is_unfit: bool,
    /// How it ended while its first prompt waited for that.
    last_word: Option<Value>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Turn {
    /// Prompts it has not taken up yet.
    waiting: Vec<String>,
    /// It is answering one.
    busy: bool,
    interrupted: bool,
    missed_a_picture: bool,
    calls: BTreeMap<String, Tool>,
    usage: Usage,
    progress: Option<(Phase, Option<String>)>,
    /// What the API refused last.
    refused: Option<failure::Refused>,
    limits: failure::Limits,
    /// The answers that a model declined to give, which another one may take over.
    declined: Vec<String>,
    /// The last thing its session keeps of this turn.
    last: Option<String>,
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
            is_cut: session.resume_at.is_some(),
            focus: session.focus().map(String::from),
            pictures_from: session.attaches.then(|| session.cwd.clone()),
            ..Self::default()
        }
    }

    fn prompt(&mut self, prompt: Prompt, out: &mut Out) {
        self.settle_mode(out);
        if take(&mut self.is_elsewhere) {
            request(out, &json!({ "subtype": "set_model", "model": self.asked.as_deref().map(name) }));
        }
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
        self.turn.get_or_insert_default().waiting.push(id);
    }

    fn settle_mode(&mut self, out: &mut Out) {
        let wanted = mode(self.mode);
        if self.running_mode != wanted {
            request(out, &json!({ "subtype": "set_permission_mode", "mode": wanted }));
            self.running_mode = wanted.into();
        }
    }

    fn progress(&mut self, phase: Phase, detail: Option<String>, out: &mut Out) {
        let Some(turn) = &mut self.turn else { return };
        let progress = Some((phase, detail.clone()));
        if turn.progress != progress {
            turn.progress = progress;
            out.event(Event::Progress { phase, detail });
        }
    }

    fn end(&mut self, outcome: Outcome, out: &mut Out) {
        if let Some(turn) = self.turn.take() {
            self.asks.clear();
            out.event(Event::Usage(turn.usage));
            out.event(Event::Done(outcome));
        }
    }
}

impl Codec for Claude {
    fn line(&mut self, line: &str, out: &mut Out) {
        // Anything else is the noise of a hook or a wrapper.
        if let Ok(line) = serde_json::from_str(line) {
            self.read(&line, out);
        }
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Prompt(prompt) | Command::Steer(prompt) => self.prompt(prompt, out),
            Command::Compact => self.prompt(Prompt { text: "/compact".into(), ..Prompt::default() }, out),
            Command::Interrupt => {
                if let Some(turn) = &mut self.turn {
                    turn.interrupted = true;
                    request(out, &json!({ "subtype": "interrupt", "cancel_queued": true }));
                }
            }
            Command::Answer { ask, reply } => self.answer(&ask, reply, out),
        }
    }

    /// Until the hooks of its start have run it holds back every request, and has no conversation to lose either.
    fn hears(&self) -> bool {
        self.session.is_some()
    }

    fn adapt(&mut self, from: &Session, to: &Session, out: &mut Out) -> bool {
        // What it left running is worth more than a new limit, which is for the process after that.
        let is_free = self.background.is_empty();
        let limit = |session: &Session| session.limit().filter(|_| is_free);
        let fixed = |session: &Session| Session {
            compaction: None,
            model: None,
            effort: None,
            speed: None,
            permission_mode: PermissionMode::Default,
            ..session.clone()
        };
        let moves = from.model != to.model;
        // This model may have the limit that the last one could not.
        let may_have_it = is_free && self.limit.is_none() && matches!(Limit::of(to), Some(Ok(_)));
        if fixed(from) != fixed(to) || limit(from) != limit(to) || moves && (to.model.is_none() || may_have_it) {
            return false;
        }
        if from.limit() != to.limit() {
            self.is_unfit = true;
            out.event(Event::Warning(limit::WAITS.into()));
        }
        if let Some(model) = to.model.as_ref().filter(|_| moves) {
            request(out, &json!({ "subtype": "set_model", "model": name(model) }));
            if let Some(limit) = self.limit.as_mut().filter(|_| is_free) {
                limit.moves(to);
                self.awaited.insert(request(out, &limit::question()), Awaited::Limit);
            }
        }
        let speeds_up = fast(to) && (moves || !fast(from));
        if speeds_up || (level(from), fast(from)) != (level(to), fast(to)) {
            // `null` gives the choice back to the program.
            let settings = json!({ "effortLevel": level(to), "fastMode": fast(to) });
            let id = request(out, &json!({ "subtype": "apply_flag_settings", "settings": settings }));
            if speeds_up {
                self.awaited.insert(id, Awaited::Fast);
            }
        }
        self.ultrathink = to.effort.as_deref() == Some(ULTRATHINK);
        self.asked = to.asked_model().map(String::from);
        self.focus = to.focus().map(String::from);
        if from.permission_mode != to.permission_mode {
            self.allow(to.permission_mode, out);
        }
        true
    }

    fn is_fit(&self) -> Option<bool> {
        if self.is_unfit { Some(false) } else { self.awaited.is_empty().then_some(true) }
    }

    /// It says what the API refused before the line that ends the turn, and may die between the two.
    fn dies(&mut self, out: &mut Out) {
        if let Some(line) = self.last_word.take() {
            self.result(&line, out);
        }
        if let Some(Turn { refused: Some(refused), limits, .. }) = &self.turn {
            let model = self.asked.as_deref().unwrap_or_default();
            let outcome = failure::outcome(Some(refused), &Value::Null, limits, model);
            self.end(outcome, out);
        }
    }

    /// One that sums up its conversation first has begun, however long that takes.
    fn unanswered(&self) -> Option<(String, Duration)> {
        let phase = self.turn.as_ref().and_then(|turn| turn.progress.as_ref());
        let sums_up = matches!(phase, Some((Phase::Compacting, _)));
        let is_silent = self.is_fit().is_none() || !self.hears();
        (is_silent && !sums_up).then(|| ("Claude Code did not start".into(), BEGINS))
    }

    /// It reads its flags before each request. A word of the prompt cannot be taken back, and nothing but a new turn
    /// makes it fast.
    fn retune(&mut self, from: &Session, to: &Session, out: &mut Out) {
        if from.effort != to.effort && to.effort.as_deref() != Some(ULTRATHINK) {
            request(out, &json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": level(to) } }));
            out.event(Event::Effort(to.effort.clone()));
        }
        if from.speed != to.speed && !fast(to) {
            request(out, &json!({ "subtype": "apply_flag_settings", "settings": { "fastMode": false } }));
            out.event(Event::Speed(to.speed.clone()));
        }
    }

    fn allow(&mut self, mode: PermissionMode, out: &mut Out) -> bool {
        self.mode = mode;
        self.settle_mode(out);
        true
    }

    fn save(&self) -> Value {
        serde_json::to_value(self).expect("the state serialises")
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
