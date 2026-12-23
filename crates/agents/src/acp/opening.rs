//! How a conversation opens: a new one, or the one of the thread, which the agent may have lost.

use super::{
    Acp, Agent, Asked, CONTROLS, State, Step, antigravity,
    controls::{After, Control, Next, Set},
    prompting::{failure, reason},
};
use crate::{Event, Failure, Out, Outcome, Session, TOKEN, read::text, rpc::Fault};
use api::{logs::Level, threads::PermissionMode};
use serde_json::{Value, json};
use std::mem::take;

impl Acp {
    /// Goes on with the conversation of the thread, or starts one.
    pub(super) fn enter(&mut self, out: &mut Out) {
        self.state = State::Opening;
        self.resumed = self.session.resume.is_some();
        // Hermes answers a resume of a conversation it lost with another one, and does not say so.
        let resumes = self.can("/sessionCapabilities/resume") && self.agent != Agent::Hermes;
        if self.resumed && !resumes && !self.can("/loadSession") {
            // It only knows a conversation for as long as its process lives.
            return self.stays_closed(self.lost("it cannot go back to one"), out);
        }
        let method = match self.resumed {
            false => "session/new",
            true if resumes => "session/resume",
            true => "session/load",
        };
        let takes_servers = self.about["agentCapabilities"]["mcpCapabilities"]["http"] == true;
        let servers = self.session.servers.iter().filter(|_| takes_servers).map(|server| {
            let headers = [json!({ "name": "Authorization", "value": format!("Bearer {TOKEN}") })];
            json!({ "type": "http", "name": server.name, "url": server.url, "headers": headers })
        });
        let servers = servers.collect::<Vec<_>>();
        match self.place(servers) {
            Ok(params) if self.resumed => self.ask(method, params, Asked::Conversation, out),
            Ok(params) => {
                self.rpc.ask(out, method, params, Asked::Conversation);
            }
            Err(message) => self.stays_closed(Outcome::Failed { why: Failure::Other, message }, out),
        }
    }

    /// The folder of a conversation, and what the agent has to know with it.
    fn place(&self, servers: Vec<Value>) -> Result<Value, String> {
        let mut params = json!({ "cwd": self.session.cwd, "mcpServers": servers });
        if self.agent == Agent::Antigravity
            && let Some(meta) = antigravity::meta(&self.about, &self.session)?
        {
            params["_meta"] = meta;
        }
        Ok(params)
    }

    /// Nothing opened. The next prompt tries again.
    pub(super) fn stays_closed(&mut self, outcome: Outcome, out: &mut Out) {
        self.state = State::Closed;
        self.finish(outcome, out);
    }

    /// Says which conversation this is.
    pub(super) fn name(&mut self, out: &mut Out) {
        if take(&mut self.unnamed) {
            out.event(Event::Session { id: self.id().into(), resume_at: None });
        }
    }

    fn id(&self) -> &str {
        self.session.resume.as_deref().unwrap_or_default()
    }

    fn warn(&self, what: &str, out: &mut Out) {
        out.event(Event::Log(Level::Warn, format!("acp: {} {what}", self.session.name)));
    }

    fn lost(&self, reason: &str) -> Outcome {
        let message = format!(
            "{} no longer has this conversation ({reason}). Send the message again: Boite starts a new session that \
             carries the conversation so far.",
            self.session.name
        );
        Outcome::Failed { why: Failure::Lost, message }
    }

    pub(super) fn opened(&mut self, told: Result<Value, Fault>, out: &mut Out) {
        let told = match told {
            // It says nothing when it does not know a conversation.
            Ok(told) if self.resumed && self.agent == Agent::Hermes && told["modes"].is_null() => {
                self.warn(&format!("answered session/load {} with no session", self.id()), out);
                return self.stays_closed(self.lost("it answered the load with no session"), out);
            }
            Ok(told) => told,
            Err(fault) if !self.resumed => return self.stays_closed(failure(&fault), out),
            Err(fault) => {
                let reason = reason(&fault);
                self.warn(&format!("refused to load the session {}: {reason}", self.id()), out);
                let why = match fault.code {
                    -32000 | -32800 => Failure::Other,
                    _ if is_gone(&fault) => return self.stays_closed(self.lost(&reason), out),
                    _ => Failure::Unsure,
                };
                let name = &self.session.name;
                let message = format!(
                    "{name} could not open this conversation ({reason}). The session is kept: send the message again to \
                     retry."
                );
                return self.stays_closed(Outcome::Failed { why, message }, out);
            }
        };
        self.session.resume.get_or_insert_with(|| text(&told["sessionId"]));
        self.unnamed = true;
        // One that dies with its process is told again to the next, which is to know of no other.
        if self.can("/loadSession") || self.can("/sessionCapabilities/resume") || self.session.look {
            self.name(out);
        }
        self.controls.open(&told, !self.resumed, self.agent);
        self.prepare();
        if self.session.look {
            self.todo = vec![Step::Set(Control::Model)];
        }
        self.meter.begin(self.session.spent.filter(|_| self.resumed));
        if !self.resumed {
            self.todo.insert(0, Step::Tell);
        }
        self.advance(out);
    }

    /// Has the next prompt look at every control first.
    pub(super) fn prepare(&mut self) {
        let tells = self.todo.contains(&Step::Tell);
        self.todo = CONTROLS.into_iter().rev().collect();
        if tells {
            self.todo.insert(0, Step::Tell);
        }
    }

    /// Does the next thing that stands between the prompt and the agent, then sends it.
    pub(super) fn advance(&mut self, out: &mut Out) {
        self.state = State::Preparing;
        while let Some(step) = self.todo.pop() {
            match step {
                Step::Learn => {
                    if !self.learned && self.controls.lacks(&self.session, self.resumed, self.agent) {
                        self.learned = true;
                        if let Ok(params) = self.place(vec![]) {
                            self.rpc.ask(out, "session/new", params, Asked::Example);
                            return;
                        }
                    }
                }
                Step::Set(control) => {
                    let next = self.controls.next(control, &self.session, self.agent);
                    self.controls.tell(out);
                    match next {
                        Next::Nothing => {}
                        Next::Ask(set) => return self.request(set, out),
                        Next::Refuse(why) => self.refused(why, out),
                    }
                }
                Step::Tell => {
                    if self.tell(out) {
                        return;
                    }
                }
            }
        }
        self.state = State::Ready;
        if !self.waiting.is_empty() {
            self.send(out);
        }
    }

    pub(super) fn request(&mut self, set: Set, out: &mut Out) {
        let (method, params) = set.request();
        self.ask(method, params, Asked::Set(set), out);
    }

    pub(super) fn set(&mut self, set: Set, told: Result<Value, Fault>, out: &mut Out) {
        let after = self.controls.answered(set, told, &self.session, self.agent);
        self.controls.tell(out);
        match after {
            After::Go => self.advance(out),
            After::Ask(set) => self.request(set, out),
            // Nobody waits for it any more.
            After::Wait(..) if self.waiting.is_empty() && !self.todo.contains(&Step::Tell) => self.advance(out),
            After::Wait(set, wait) => self.again = Some((set, wait)),
            After::Refuse(why) => {
                self.refused(why, out);
                self.advance(out);
            }
        }
    }

    /// The answer would come from another model than the one that was chosen, so no prompt goes. Without one, nobody has to
    /// know: the next one asks again.
    fn refused(&mut self, why: String, out: &mut Out) {
        if !self.waiting.is_empty() {
            // After the end of the turn, nobody would hear of them.
            if take(&mut self.todo).contains(&Step::Tell) {
                self.tell(out);
            }
            self.finish(Outcome::Failed { why: Failure::Other, message: why }, out);
        }
    }

    /// Says which models there are. True when a conversation that was only opened for that has to go first.
    fn tell(&mut self, out: &mut Out) -> bool {
        out.event(Event::Offers(self.controls.known()));
        let models = self.controls.models(self.agent);
        self.controls.forget_names(self.agent);
        if self.session.look && self.can("/sessionCapabilities/delete") {
            self.ask("session/delete", json!({}), Asked::Removal(models), out);
            return true;
        }
        if !models.is_empty() || self.session.look {
            out.event(Event::Models(models));
        }
        false
    }

    /// What another conversation says of the agent, which then has one too many.
    pub(super) fn learns(&mut self, told: &Value, out: &mut Out) {
        self.controls.learn(told, self.agent);
        out.event(Event::Offers(self.controls.known()));
        let models = self.controls.models(self.agent);
        if self.can("/sessionCapabilities/delete") {
            let id = json!({ "sessionId": told["sessionId"] });
            self.rpc.ask(out, "session/delete", id, Asked::Removal(vec![]));
        }
        if !models.is_empty() {
            out.event(Event::Models(models));
        }
    }

    /// What of a session needs another process when it changes.
    pub(super) fn fixed(&self, session: &Session) -> Session {
        Session {
            model: None,
            effort: None,
            speed: None,
            permission_mode: PermissionMode::Default,
            instructions: String::new(),
            known: Value::Null,
            spent: None,
            summary: None,
            strict: false,
            // Those are for agents that take them as they start, which hear of a limit by a variable here.
            suggests: false,
            sums_up: false,
            attaches: false,
            is_brief: false,
            compact_at: None,
            compacts_beside: false,
            summary_focus: None,
            // An agent that it started may still be there, unseen, and would go with this process.
            stamp: if self.launches.is_empty() { session.stamp.clone() } else { String::new() },
            ..session.clone()
        }
    }
}

/// Whether the agent lost the conversation. What it only failed to read may be there the next time.
pub fn is_gone(fault: &Fault) -> bool {
    let is_named = |text: &str| {
        let text = text.to_lowercase();
        let gone =
            ["not found", "no such", "unknown", "does not exist", "doesn't exist", "missing", "expired", "deleted"];
        let after =
            |what: &str| text.split_once(what).is_some_and(|(_, rest)| gone.iter().any(|how| rest.contains(how)));
        let before = ["no such ", "unknown ", "missing "]
            .iter()
            .any(|how| text.contains(&format!("{how}session")) || text.contains(&format!("{how}conversation")));
        before || after("session") || after("conversation")
    };
    matches!(fault.code, -32002 | -32601)
        || is_named(&fault.message)
        || fault.data["details"].as_str().is_some_and(is_named)
}
