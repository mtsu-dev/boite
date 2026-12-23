//! How a conversation of the server is opened: the server itself, the conversation, then all it offers.

use super::{
    Bridge, Call, Do, PATIENCE, Server, Start, Steps, To, config,
    controls::{Controls, primary},
    cost, encode,
};
use crate::{
    read::{list, text, words},
    rpc::{Fault, answer},
};
use serde_json::{Map, Value, json};
use std::time::Duration;

/// A server that begins has no agent and no model for a moment. What it waits before it asks for them again.
const AGAIN: [u64; 6] = [0, 250, 500, 1000, 1000, 2000];

#[derive(Debug)]
pub(super) struct Opening {
    request: Value,
    /// The conversation to go on with.
    known: Option<String>,
    session: Value,
    /// The models, the one it takes by itself, the agents, the commands and the servers of tools.
    parts: [Option<Value>; 5],
    /// How often the models, the agents and the servers were asked for again.
    tries: [usize; 3],
}

const PARTS: [&str; 5] = ["model", "model/default", "agent", "command", "mcp"];
const MODELS: usize = 0;
const PREFERRED: usize = 1;
pub const AGENTS: usize = 2;
const SERVERS: usize = 4;

impl Bridge {
    pub(super) fn open(&mut self, request: Value, params: &Value, steps: &mut Steps) {
        let known = params["sessionId"].as_str().map(String::from);
        let guess = known.as_ref().and_then(|id| self.windows.get(id)).or_else(|| self.windows.get(&self.cwd));
        let buffer = buffer(self.limit, guess.copied());
        self.opening = Some(Opening { request, known, session: Value::Null, parts: Default::default(), tries: [0; 3] });
        match self.server {
            Server::On => self.ask_session(steps),
            Server::Starting => {}
            Server::Off => {
                self.servers = config::servers(&params["mcpServers"]);
                self.start(buffer, steps);
            }
        }
    }

    pub(super) fn start(&mut self, buffer: Option<u64>, steps: &mut Steps) {
        (self.server, self.buffer, self.is_read) = (Server::Starting, buffer, false);
        steps.todo.push(Do::Start(Start { servers: self.servers.clone(), buffer }));
    }

    /// The server takes calls, or could not be started.
    pub fn started(&mut self, result: Result<(), String>, steps: &mut Steps) {
        self.server = if result.is_ok() { Server::On } else { Server::Off };
        match result {
            Ok(()) if self.opening.is_some() => self.ask_session(steps),
            Ok(()) => self.go(steps),
            Err(message) => {
                let fault = Fault { code: -32603, message, data: Value::Null };
                match self.opening.take() {
                    Some(opening) => steps.fail(&opening.request, &fault),
                    None => self.give_up(&fault, steps),
                }
            }
        }
    }

    fn ask_session(&self, steps: &mut Steps) {
        match self.opening.as_ref().and_then(|opening| opening.known.as_ref()) {
            Some(known) => steps.call("GET", format!("/api/session/{}", encode(known)), None, To::Session),
            None => {
                let place = json!({ "location": { "directory": self.cwd } });
                steps.call("POST", "/api/session".into(), Some(place), To::Session);
            }
        }
    }

    fn ask_parts(&self, steps: &mut Steps) {
        (0..parts(&self.servers)).for_each(|part| self.ask_part(part, 0, steps));
    }

    fn ask_part(&self, part: usize, wait: u64, steps: &mut Steps) {
        let path = format!("/api/{}?location%5Bdirectory%5D={}", PARTS[part], encode(&self.cwd));
        let after = Duration::from_millis(wait);
        let to = To::Part(part, self.reading);
        let call = Call { method: "GET", path, body: None, to, after, patience: PATIENCE };
        steps.todo.push(Do::Call(call));
    }

    /// The server read what the person configured. What it said of its models before was without that.
    pub(super) fn has_read(&mut self, steps: &mut Steps) {
        self.is_read = true;
        self.reading += 1;
        if let Some(opening) = self.opening.as_mut().filter(|opening| !opening.session.is_null()) {
            opening.parts = Default::default();
            self.ask_parts(steps);
        }
    }

    /// `part` comes with the [reading](Bridge::has_read) it was asked in.
    pub(super) fn opens(&mut self, part: Option<(usize, u64)>, result: Result<Value, Fault>, steps: &mut Steps) {
        let Some(opening) = &mut self.opening else { return };
        if part.is_some_and(|(_, reading)| reading != self.reading) {
            return;
        }
        let told = match result {
            Ok(mut told) => told["data"].take(),
            // One that does not say how they are is not waited for.
            Err(_) if part.is_some_and(|(part, _)| part == SERVERS) => Value::Null,
            Err(fault) => {
                let request = opening.request.clone();
                self.opening = None;
                return steps.fail(&request, &fault);
            }
        };
        let Some((part, _)) = part else {
            if words(&told["id"]).is_empty() {
                let message = "OpenCode session.id must be a nonempty string".into();
                steps.fail(&opening.request, &Fault { code: -32603, message, data: Value::Null });
                self.opening = None;
                return;
            }
            opening.session = told;
            return self.ask_parts(steps);
        };
        let [models, agents, servers] = &mut opening.tries;
        // There is always an agent, so none is one that it did not read yet. Without a model at first, those that come
        // are its own, and those of the person after them: it says when it has them all. A model that is asked before the
        // servers are there does not see their tools.
        let again = match part {
            MODELS if !self.is_read && (*models > 0 || list(&told).next().is_none()) => Some(models),
            AGENTS if primary(&told).is_empty() => Some(agents),
            SERVERS if told.is_array() && !self.servers.keys().all(|name| is_there(&told, name)) => Some(servers),
            _ => None,
        };
        if let Some(tries) = again
            && let Some(wait) = AGAIN.get(*tries)
        {
            *tries += 1;
            if part == MODELS {
                opening.parts[PREFERRED] = None;
                self.ask_part(PREFERRED, *wait, steps);
            }
            return self.ask_part(part, *wait, steps);
        }
        opening.parts[part] = Some(told);
        if opening.parts[..parts(&self.servers)].iter().all(Option::is_some) {
            self.opened(steps);
        }
    }

    fn opened(&mut self, steps: &mut Steps) {
        let Some(Opening { request, known, session, parts, .. }) = self.opening.take() else { return };
        self.is_read = true;
        let [models, preferred, agents, commands, _] = parts.map(Option::unwrap_or_default);
        let controls = Controls::new(&session, &models, &preferred, primary(&agents), &commands);
        let id = text(&session["id"]);
        let told = json!({ "sessionId": id, "configOptions": controls.options() });
        // A second one only says what a new conversation would start with.
        if self.conversation.is_empty() || known.is_some() {
            (self.conversation, self.controls, self.cost) = (id, controls, cost(&session));
            self.remember(steps);
            let commands = self.controls.commands();
            self.tell(json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands }), steps);
        }
        answer(&mut steps.out, &request, told);
    }

    /// The next process here starts with what this one learned.
    pub(super) fn remember(&mut self, steps: &mut Steps) {
        let Some(window) = self.controls.ceiling() else { return };
        for place in [&self.conversation, &self.cwd] {
            if self.windows.insert(place.clone(), window) != Some(window) {
                steps.todo.push(Do::Remember(place.clone(), window));
            }
        }
    }
}

/// How many of the parts are asked for. Without a server of ours, nobody waits for those of the person.
fn parts(servers: &Map<String, Value>) -> usize {
    if servers.is_empty() { SERVERS } else { PARTS.len() }
}

/// Whether a server is connected, or never will be.
fn is_there(servers: &Value, name: &str) -> bool {
    list(servers).any(|server| server["name"] == name && server["status"]["status"] != "pending")
}

/// What has to stay free in the window for a conversation to be summed up at the limit. Without one, OpenCode decides.
pub fn buffer(limit: Option<u64>, window: Option<u64>) -> Option<u64> {
    let (limit, window) = (limit?, window?);
    (limit < window).then(|| window - limit)
}
