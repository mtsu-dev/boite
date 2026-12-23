//! The Agent Client Protocol (agentclientprotocol.com), which OpenCode, Antigravity, Grok, Hermes and Vibe speak.
//!
//! Each prompt first sets what it wants changed of the model, the effort and the mode, one request at a time, and is
//! sent last. What only one agent does is in [`Agent`].

mod agent;
mod calls;
mod options;
pub mod protected;
#[cfg(test)]
mod tests;

use crate::{
    Codec, Command, Event, Failure, Launch, Out, Outcome, Prompt, Session, TOKEN, cache,
    read::{list, task, text},
    rpc::{Fault, Message, Rpc, notify, refuse},
};
use agent::Agent;
use api::{threads, turns::Usage};
use calls::Cards;
use options::{Control, Options};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, mem::take};

/// What each answer of the agent is for.
#[derive(Debug, Serialize, Deserialize)]
enum Asked {
    Introduction,
    Conversation,
    /// A control, and the value it was asked to take.
    Set(Control, String),
    Prompt,
    /// Words added to the prompt that runs. They come back if it does not take them.
    Steer(Prompt),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum State {
    /// No conversation is open. The next prompt opens one.
    Closed,
    /// The agent has something to do before a prompt can go: to open the conversation, or to change a control.
    #[default]
    Preparing,
    Ready,
    Answering,
    /// The person stopped the prompt, and the agent has not said yet that it did.
    Stopping,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Acp {
    rpc: Rpc<Asked>,
    agent: Agent,
    /// What it answered to `initialize`.
    about: Value,
    /// What is wanted. `resume` is the conversation that is open.
    session: Session,
    state: State,
    options: Options,
    /// The controls to look at before the prompt goes.
    todo: Vec<Control>,
    /// What the agent has not been given yet: a prompt, or words it cannot be given while it answers.
    waiting: Vec<Prompt>,
    /// The permissions that wait: the id of the request, and the answers it takes.
    asks: BTreeMap<String, (Value, Value)>,
    cards: Cards,
    usage: Usage,
    /// The message whose text was the last thing it said.
    message: Option<String>,
    /// Text that may be a failure: see [`Agent::failure`].
    held: String,
}

pub fn launch(session: &Session) -> Launch {
    Launch { program: session.program.clone(), args: Agent::of(&session.program).args(session), ..Launch::default() }
}

impl Acp {
    pub fn open(session: &Session, out: &mut Out) -> Self {
        let agent = Agent::of(&session.program);
        let mut acp = Self { agent, session: session.clone(), ..Self::default() };
        let info = json!({ "name": agent.client(), "version": env!("CARGO_PKG_VERSION") });
        let hello = json!({ "protocolVersion": 1, "clientCapabilities": {}, "clientInfo": info });
        acp.rpc.ask(out, "initialize", hello, Asked::Introduction);
        acp
    }

    fn ask(&mut self, method: &str, mut params: Value, to: Asked, out: &mut Out) {
        if let Some(id) = &self.session.resume {
            params["sessionId"] = json!(id);
        }
        self.rpc.ask(out, method, params, to);
    }

    /// Goes on with the conversation of the thread, or starts one.
    fn enter(&mut self, out: &mut Out) {
        self.state = State::Preparing;
        let resumes = !self.about["agentCapabilities"]["sessionCapabilities"]["resume"].is_null();
        let method = match self.session.resume {
            None => "session/new",
            Some(_) if resumes => "session/resume",
            Some(_) => "session/load",
        };
        let takes_servers = self.about["agentCapabilities"]["mcpCapabilities"]["http"] == true;
        let servers = self.session.servers.iter().filter(|_| takes_servers).map(|server| {
            let headers = [json!({ "name": "Authorization", "value": format!("Bearer {TOKEN}") })];
            json!({ "type": "http", "name": server.name, "url": server.url, "headers": headers })
        });
        let servers = servers.collect::<Vec<_>>();
        let params = json!({ "cwd": self.session.cwd, "mcpServers": servers, "_meta": self.agent.meta() });
        self.ask(method, params, Asked::Conversation, out);
    }

    fn opened(&mut self, told: &Value, out: &mut Out) {
        let id = self.session.resume.get_or_insert_with(|| text(&told["sessionId"])).clone();
        out.event(Event::Session { id, resume_at: None });
        self.options.read(told);
        let models = options::models(told, self.agent);
        if !models.is_empty() {
            out.event(Event::Models(models));
        }
        self.advance(out);
    }

    /// Does the next thing that stands between the prompt and the agent, then sends it.
    fn advance(&mut self, out: &mut Out) {
        if self.waiting.is_empty() {
            return;
        }
        while let Some(control) = self.todo.pop() {
            if let Some((method, params, value)) = self.options.change(control, &self.session) {
                self.state = State::Preparing;
                return self.ask(method, params, Asked::Set(control, value), out);
            }
        }
        if self.session.protected.is_some() && !self.options.keeps(self.session.permission_mode) {
            return self
                .fail("execution.acp.permissionMode: native agent offers no exact mode for this conversation", out);
        }
        if let Some(model) = self.options.model().filter(|model| self.session.model.as_deref() != Some(model)) {
            out.event(Event::Model(model.into()));
        }
        let mut blocks = vec![];
        for prompt in take(&mut self.waiting) {
            let (text, images) = prompt.split();
            if !images.is_empty() && self.about["agentCapabilities"]["promptCapabilities"]["image"] != true {
                return self.fail("The agent takes no images. Send the prompt without them.", out);
            }
            blocks.push(json!({ "type": "text", "text": text }));
            blocks.extend(
                images
                    .into_iter()
                    .map(|(mime_type, data)| json!({ "type": "image", "mimeType": mime_type, "data": data })),
            );
        }
        self.state = State::Answering;
        self.ask("session/prompt", json!({ "prompt": blocks }), Asked::Prompt, out);
    }

    fn answered(&mut self, to: Asked, result: Result<Value, Fault>, out: &mut Out) {
        let (resumed, stopped) = (self.session.resume.is_some(), self.state == State::Stopping);
        if !matches!(to, Asked::Steer(_)) {
            self.state = State::Ready;
        }
        match (to, result) {
            (Asked::Introduction, Ok(about)) => {
                if let (Some(_), Err(why)) = (&self.session.protected, protected::admit(&about)) {
                    self.state = State::Closed;
                    return self.fail(&why, out);
                }
                self.agent = self.agent.met(&about["agentInfo"]);
                self.about = about;
                self.enter(out);
            }
            (Asked::Conversation, Ok(told)) if !resumed || !self.agent.forgot(&told) => self.opened(&told, out),
            (Asked::Introduction | Asked::Conversation, Err(fault)) if !resumed || !is_gone(&fault) => {
                self.state = State::Closed;
                self.finish(failure(&fault), out);
            }
            (Asked::Introduction | Asked::Conversation, _) => {
                self.state = State::Closed;
                let message = "The agent no longer has this conversation.".into();
                self.finish(Outcome::Failed { why: Failure::Lost, message }, out);
            }
            // The answer would come from another model than the one that was chosen.
            (Asked::Set(Control::Model, value), Err(fault)) => {
                self.fail(&format!("The agent refused the model {value}: {}.", reason(&fault)), out);
            }
            (Asked::Set(Control::Mode, value), Err(fault)) if self.session.protected.is_some() => {
                let why = reason(&fault);
                self.fail(&format!("execution.acp.permissionMode: native agent refused {value}: {why}"), out);
            }
            (Asked::Set(control, value), told) => {
                self.options.set(control, value, &told.unwrap_or_default());
                self.advance(out);
            }
            (Asked::Prompt, Ok(told)) => self.prompted(&told, stopped, out),
            (Asked::Prompt, Err(fault)) => self.finish(failure(&fault), out),
            (Asked::Steer(_), Ok(told)) if told["outcome"] != "promptRequired" => {}
            (Asked::Steer(prompt), _) => self.waiting.push(prompt),
        }
    }

    /// The agent is done with a prompt. The turn goes on if words were added to it that it does not have.
    fn prompted(&mut self, told: &Value, stopped: bool, out: &mut Out) {
        self.spend(&told["usage"], out);
        let model = self.session.model.as_deref().filter(|_| self.about["agentInfo"]["name"] == "OpenCode");
        if let Some(cached) = model.and_then(cache::opencode) {
            out.event(Event::Cached(Some(cached)));
        }
        if let Some(failure) = self.agent.failure(&take(&mut self.held)) {
            self.finish(failure, out);
        } else if !stopped && !self.waiting.is_empty() {
            self.message = self.message.take().map(|_| "before".into());
            self.advance(out);
        } else {
            let why = if stopped { Some("cancelled") } else { told["stopReason"].as_str() };
            match why {
                Some("cancelled") => self.finish(Outcome::Stopped, out),
                Some("end_turn") | None => self.finish(Outcome::Done, out),
                Some(why) => self.fail(&format!("The agent stopped: {why}."), out),
            }
        }
    }

    fn finish(&mut self, outcome: Outcome, out: &mut Out) {
        self.release(out);
        take(&mut self.waiting).iter().for_each(|prompt| out.untold(prompt));
        self.asks.clear();
        out.event(Event::Done(outcome));
    }

    fn fail(&mut self, why: &str, out: &mut Out) {
        self.finish(Outcome::Failed { why: Failure::Other, message: why.into() }, out);
    }

    fn spend(&mut self, told: &Value, out: &mut Out) {
        let count = |name: &str| told[name].as_u64().unwrap_or_default();
        let usage = &mut self.usage;
        usage.input_tokens += count("inputTokens");
        usage.output_tokens += count("outputTokens");
        usage.cache_read_tokens += count("cachedReadTokens");
        usage.cache_write_tokens += count("cachedWriteTokens");
        if *usage != Usage::default() {
            out.event(Event::Usage(*usage));
        }
    }

    fn update(&mut self, params: &Value, out: &mut Out) {
        let update = &params["update"];
        let said = text(&update["content"]["text"]);
        // What comes before the prompt was said before. Another conversation is that of a subagent.
        let answers = self.state >= State::Answering && params["sessionId"].as_str() == self.session.resume.as_deref();
        match update["sessionUpdate"].as_str().unwrap_or_default() {
            "available_commands_update" => out.event(Event::Commands(commands(update))),
            "config_option_update" | "current_mode_update" => self.options.read(update),
            _ if !answers => {}
            "agent_message_chunk" | "agent_thought_chunk" if said.is_empty() => {}
            "agent_message_chunk" => self.say(said, text(&update["messageId"]), out),
            "agent_thought_chunk" => {
                self.release(out);
                out.event(Event::Thinking(said));
            }
            "tool_call" | "tool_call_update" => {
                self.release(out);
                self.cards.update(update, self.agent, out);
            }
            "plan" => {
                let steps = list(&update["entries"]).enumerate();
                out.event(Event::Tasks(steps.map(|step| task(step, "content")).collect()));
            }
            "usage_update" => {
                // Some say none after a prompt that failed or was stopped.
                if let Some(tokens) = update["used"].as_u64().filter(|tokens| *tokens > 0) {
                    out.event(Event::Context {
                        tokens,
                        window: update["size"].as_u64().filter(|size| *size > 0),
                        breakdown: None,
                    });
                }
            }
            "session_info_update" => self.agent.news(&update["_meta"]).into_iter().for_each(|event| out.event(event)),
            _ => {}
        }
    }

    fn say(&mut self, said: String, message: String, out: &mut Out) {
        // Two messages in a row are two paragraphs.
        if self.message.replace(message.clone()).is_some_and(|last| last != message) {
            out.event(Event::Text("\n\n".into()));
        }
        if self.held.is_empty() && self.agent.failure(&said).is_none() {
            out.event(Event::Text(said));
        } else {
            self.held += &said;
        }
    }

    /// Something follows the text: what was held back of it is no failure.
    fn release(&mut self, out: &mut Out) {
        self.message = None;
        if !self.held.is_empty() {
            out.event(Event::Text(take(&mut self.held)));
        }
    }
}

impl Codec for Acp {
    fn line(&mut self, line: &str, out: &mut Out) {
        match self.rpc.read(line) {
            Some(Message::Notice { method, params }) if method == "session/update" => self.update(&params, out),
            Some(Message::Request { id, method, params }) if method == "session/request_permission" => {
                self.permission(id, &params, out);
            }
            Some(Message::Request { id, .. }) => refuse(out, &id, -32601, "Boite does not do this."),
            Some(Message::Answer { to, result }) => self.answered(to, result, out),
            Some(Message::Notice { .. }) | None => {}
        }
    }

    fn command(&mut self, command: Command, out: &mut Out) {
        match command {
            Command::Prompt(prompt) => {
                self.waiting.push(prompt);
                self.todo = vec![Control::Mode, Control::Effort, Control::Model];
                (self.cards, self.usage) = (Cards::default(), Usage::default());
                if self.state == State::Closed {
                    self.enter(out);
                } else if self.state == State::Ready {
                    self.advance(out);
                }
            }
            Command::Compact => {
                self.command(Command::Prompt(Prompt { text: "/compact".into(), ..Prompt::default() }), out);
            }
            Command::Steer(prompt) => match self.agent.steer(&prompt).filter(|_| self.state == State::Answering) {
                Some((method, params)) => self.ask(method, params, Asked::Steer(prompt), out),
                None => self.waiting.push(prompt),
            },
            Command::Interrupt => {
                take(&mut self.asks).values().for_each(|(id, _)| calls::decide(id, Value::Null, out));
                if self.state >= State::Answering {
                    self.state = State::Stopping;
                    notify(out, "session/cancel", json!({ "sessionId": self.session.resume }));
                } else {
                    self.finish(Outcome::Stopped, out);
                }
            }
            Command::Answer { ask, reply } => self.reply(&ask, reply, out),
        }
    }

    /// What the agent takes as an argument needs another process. The rest is set before the next prompt.
    fn adapt(&mut self, from: &Session, to: &Session, _: &mut Out) -> bool {
        let fixed = |Session { cwd, home, resume, .. }: &Session| (cwd.clone(), home.clone(), resume.clone());
        let takes = launch(from) == launch(to) && fixed(from) == fixed(to);
        if takes {
            self.session = Session { resume: self.session.resume.take(), ..to.clone() };
        }
        takes
    }

    fn save(&self) -> Value {
        json!(self)
    }
}

fn commands(update: &Value) -> Vec<threads::Command> {
    let text = |value: &Value| value.as_str().filter(|text| !text.is_empty()).map(Into::into);
    let command = |told: &Value| {
        let (description, hint) = (text(&told["description"]), text(&told["input"]["hint"]));
        Some(threads::Command { name: text(&told["name"])?, description, hint })
    };
    list(&update["availableCommands"]).filter_map(command).collect()
}

/// Whether the agent lost the conversation. All that OpenCode 1 says of it is that its `session` service failed.
fn is_gone(fault: &Fault) -> bool {
    let text = fault.message.to_lowercase();
    let missing = ["not found", "no such", "unknown", "does not exist"].iter().any(|how| text.contains(how));
    matches!(fault.code, -32002 | -32601)
        || fault.data["service"] == "session"
        || missing && (text.contains("session") || text.contains("conversation"))
}

fn failure(fault: &Fault) -> Outcome {
    let why = match (fault.code, fault.data["status"].as_u64()) {
        (-32000, _) | (_, Some(401)) => Failure::SignedOut,
        (_, Some(429 | 500..=599)) => Failure::Busy,
        _ => Failure::Other,
    };
    Outcome::Failed { why, message: reason(fault) }
}

/// The reason of the agent, which may hide behind a bare "Internal error".
fn reason(fault: &Fault) -> String {
    let text = fault.data["details"].as_str().filter(|text| !text.is_empty()).unwrap_or(&fault.message);
    text.trim_start_matches("Internal error:").trim().trim_end_matches('.').chars().take(400).collect()
}
