//! What Codex is told, and when: a conversation, its turns, and what changes while one runs.

use super::{Asked, Change, Codex, State, protected, settings};
use crate::{Command, Event, Out, Prompt, Session};
use api::threads::Phase;
use serde_json::{Value, json};
use std::mem::{discriminant, take};

/// The sounds that Codex passes on, by the ends of their names. It refuses the others.
pub const SOUNDS: [&str; 5] = ["wav", "mp3", "m4a", "webm", "ogg"];

impl Codex {
    pub(super) fn open_thread(&mut self, out: &mut Out) {
        let Session { cwd, permission_mode, instructions, .. } = &self.session;
        let (approval, sandbox) = settings::policy(*permission_mode);
        let instructions = Some(instructions).filter(|text| !text.is_empty());
        // A Codex signed in to OpenAI has an agent of its own answer what it asks, unless it is told who does.
        let mut thread = json!({ "cwd": cwd, "model": self.session.asked_model(), "approvalPolicy": approval,
            "approvalsReviewer": "user", "sandbox": sandbox, "config": self.settings(),
            "developerInstructions": instructions });
        if self.session.bare || self.session.private {
            thread["ephemeral"] = json!(true);
        }
        if self.session.bare {
            (thread["approvalPolicy"], thread["sandbox"]) = (json!("never"), json!("read-only"));
        }
        if let Some(held) = &self.session.protected {
            protected::hold(held, &self.session.servers, &self.servers_off(), &mut thread);
        }
        let method = match &self.thread {
            Some(id) => {
                thread["threadId"] = json!(id);
                thread["excludeTurns"] = json!(true);
                match &self.session.resume_at {
                    Some(turn) => {
                        thread["lastTurnId"] = json!(turn);
                        "thread/fork"
                    }
                    None => "thread/resume",
                }
            }
            None => "thread/start",
        };
        (self.state, self.moved) = (State::Opening, false);
        self.rpc.ask(out, method, thread, Asked::Open);
    }

    /// Tells Codex whatever it can take now.
    pub(super) fn go_on(&mut self, out: &mut Out) {
        while !self.waiting.is_empty() && !self.waits_for_skills() {
            match (&self.state, &self.waiting[0]) {
                (State::Shut, Command::Prompt(_) | Command::Compact) => return self.open_thread(out),
                (State::Opening | State::Starting, _) | (State::Running(_), Command::Prompt(_) | Command::Compact) => {
                    return;
                }
                _ => {}
            }
            let command = self.waiting.remove(0);
            let thread = &self.thread;
            match (command, &self.state) {
                (Command::Prompt(prompt), _) => self.start(prompt, out),
                (Command::Compact, _) => {
                    self.rpc.ask(out, "thread/compact/start", json!({ "threadId": thread }), Asked::Turn);
                    self.state = State::Starting;
                    self.turn.is_compaction = true;
                }
                (Command::Steer(prompt), State::Running(turn)) => {
                    let input = self.input(prompt.clone());
                    let mut more = json!({ "threadId": thread, "expectedTurnId": turn, "input": input });
                    if let Some(mark) = prompt.added {
                        // It accepts this long before it reads it, and names it again then.
                        more["clientUserMessageId"] = mark.to_string().into();
                    }
                    self.rpc.ask(out, "turn/steer", more, Asked::Steer(prompt));
                }
                (Command::Interrupt, State::Running(turn)) => {
                    let turn = json!({ "threadId": thread, "turnId": turn });
                    self.leave_asks(out);
                    self.rpc.ask(out, "turn/interrupt", turn, Asked::Nothing);
                }
                // The turn they were for is over.
                (Command::Steer(prompt), _) => out.untold(&prompt),
                (Command::Interrupt | Command::Answer { .. }, _) => {}
            }
            if self.state == State::Starting && self.session.asked_model().is_none() {
                out.events.extend(self.served.clone().map(Event::Model));
            }
        }
        self.tune(out);
    }

    /// What the turn that runs is to go on with. One that Codex has yet to be told of has it from the start.
    pub(super) fn change(&mut self, from: &Session, to: &Session, out: &mut Out) {
        // No effort at all would leave the one it has.
        let effort = to.effort.clone().filter(|_| from.effort != to.effort).map(Change::Effort);
        let speed = (from.speed != to.speed).then(|| Change::Speed(to.speed.clone()));
        let is_told = matches!(self.state, State::Starting | State::Running(_));
        for change in effort.into_iter().chain(speed).filter(|_| !is_told || !self.is_fixed) {
            if is_told {
                self.turn.changes.retain(|known| discriminant(known) != discriminant(&change));
                self.turn.changes.push(change);
                continue;
            }
            match &change {
                Change::Effort(effort) => self.session.effort = Some(effort.clone()),
                Change::Speed(speed) => self.session.speed.clone_from(speed),
            }
            out.event(change.done());
        }
    }

    fn tune(&mut self, out: &mut Out) {
        let State::Running(turn) = &self.state else { return };
        if self.turn.changes.is_empty() {
            return;
        }
        let mut told = json!({ "threadId": self.thread, "turnId": turn });
        for change in &self.turn.changes {
            match change {
                Change::Effort(effort) => told["effort"] = json!(effort),
                Change::Speed(speed) => told["serviceTier"] = json!(speed),
            }
        }
        self.rpc.ask(out, "turn/settings/update", told, Asked::Tune(take(&mut self.turn.changes)));
    }

    fn start(&mut self, prompt: Prompt, out: &mut Out) {
        let Session { effort, speed, permission_mode, .. } = &self.session;
        let mut turn = json!({ "threadId": self.thread, "input": self.input(prompt), "model": self.session.asked_model(),
            "effort": effort, "serviceTier": speed.as_deref().unwrap_or("default") });
        if self.moved && self.session.protected.is_none() {
            let (approval, sandbox) = settings::policy(*permission_mode);
            turn["approvalPolicy"] = json!(approval);
            turn["sandboxPolicy"] = self.sandbox(sandbox);
        }
        self.rpc.ask(out, "turn/start", turn, Asked::Turn);
        out.event(Event::phase(Phase::Waiting));
        self.state = State::Starting;
    }

    /// The same sandbox in the words of `turn/start`, which forgets the person's configuration unless it is repeated.
    fn sandbox(&self, name: &str) -> Value {
        let own = &self.workspace;
        match name {
            "workspace-write" => json!({
                "type": "workspaceWrite",
                "writableRoots": own["writable_roots"].as_array().cloned().unwrap_or_default(),
                "networkAccess": own["network_access"] == true,
                "excludeTmpdirEnvVar": own["exclude_tmpdir_env_var"] == true,
                "excludeSlashTmp": own["exclude_slash_tmp"] == true,
            }),
            "read-only" => json!({ "type": "readOnly", "networkAccess": false }),
            _ => json!({ "type": "dangerFullAccess" }),
        }
    }

    fn input(&self, prompt: Prompt) -> Vec<Value> {
        let hears = self.model().is_some_and(|model| self.listeners.contains(model));
        let (mut text, images, sounds) = prompt.split_for(if hears { &SOUNDS } else { &[] });
        // The menu writes `/name`. Codex reads `$name`, and the file beside it.
        let rest = text.trim_start();
        let name = rest.strip_prefix('/').and_then(|rest| rest.split(char::is_whitespace).next());
        let skill = name.and_then(|name| Some((name.to_string(), self.skills.get(name)?)));
        if skill.is_some() {
            let slash = text.len() - rest.len();
            text.replace_range(slash..=slash, "$");
        }
        let mut input = vec![json!({ "type": "text", "text": text, "text_elements": [] })];
        input.extend(skill.map(|(name, path)| json!({ "type": "skill", "name": name, "path": path })));
        input.extend(
            images
                .into_iter()
                .map(|(mime_type, data)| json!({ "type": "image", "url": format!("data:{mime_type};base64,{data}") })),
        );
        input.extend(sounds.into_iter().map(|path| json!({ "type": "localAudio", "path": path })));
        input
    }

    /// The model that answers, as far as it is known.
    pub(super) fn model(&self) -> Option<&str> {
        self.session.asked_model().or(self.served.as_deref())
    }
}
