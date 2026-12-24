//! A prompt, from its words to its end.
//!
//! The server takes words into an inbox and says later that they reached the model. It may say that before it has
//! answered the request that brought them, and an execution may end while other words are on their way. So what it says
//! during such a request waits for the answer, and an end counts once nothing is left in the inbox.

use super::{Bridge, Call, Do, Server, Steps, To, cost, opening::buffer};
use crate::{
    read::{list, words},
    rpc::{Fault, answer},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    mem::{replace, take},
    time::Duration,
};

/// How long the end of a prompt waits for what it cost.
const LAST_PATIENCE: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
pub struct Run {
    pub number: u64,
    request: Value,
    prompt: Value,
    /// What it cost before was asked.
    asked_cost: bool,
    is_sent: bool,
    is_admitted: bool,
    pub is_stopped: bool,
    /// It is there to sum up the conversation.
    pub compacts: bool,
    /// Words are on their way to the server.
    pub in_flight: bool,
    /// The request that brought them, when they were added.
    steer: Option<Value>,
    /// Those that come after.
    steers: VecDeque<(Value, Value)>,
    /// What the server said meanwhile.
    pub held: Vec<Value>,
    inbox: BTreeSet<String>,
    /// How its execution ended, with something still in the inbox.
    end: Option<End>,
    tokens: Tokens,
    /// It failed at that, however it ends.
    pub failure: Option<String>,
}

#[derive(Debug, Default)]
pub struct End {
    pub is_cancelled: bool,
    pub error: Option<String>,
    /// It waits for a quota: in so many milliseconds, or nobody knows.
    pub limit: Option<Value>,
}

/// A prompt that is over, and not told yet.
#[derive(Debug)]
pub struct Ending {
    number: u64,
    request: Value,
    end: End,
    usage: Value,
    /// How many answers it waits for.
    waits: u8,
}

#[derive(Clone, Copy, Debug, Default)]
struct Tokens([u64; 5]);

impl Tokens {
    const NAMES: [&str; 5] = ["inputTokens", "outputTokens", "thoughtTokens", "cachedReadTokens", "cachedWriteTokens"];

    fn of(told: &Value) -> Self {
        let cache = &told["cache"];
        let counts = [&told["input"], &told["output"], &told["reasoning"], &cache["read"], &cache["write"]];
        Self(counts.map(|count| count.as_u64().unwrap_or_default()))
    }

    fn total(self) -> u64 {
        self.0.iter().sum()
    }
}

impl Bridge {
    pub(super) fn is_at(&self, prompt: u64) -> bool {
        self.run.as_ref().is_some_and(|run| run.number == prompt)
    }

    pub(super) fn prompt(&mut self, request: Value, prompt: &Value, steps: &mut Steps) {
        if self.run.is_some() || self.ending.is_some() || self.conversation.is_empty() {
            let message = "OpenCode already has a prompt in flight".into();
            return steps.fail(&request, &Fault { code: -32603, message, data: Value::Null });
        }
        self.calls.clear();
        self.prompts += 1;
        self.run = Some(Run { number: self.prompts, request, prompt: prompt.clone(), ..Run::default() });
        self.go(steps);
    }

    /// Sends the words, once the server is as it has to be for them. One that starts calls this when it is there.
    pub(super) fn go(&mut self, steps: &mut Steps) {
        if self.server == Server::Starting {
            return;
        }
        let wanted = buffer(self.limit, self.controls.ceiling());
        let is_free = self.work.is_empty();
        let Some(run) = self.run.as_mut().filter(|run| !run.is_sent) else { return };
        if self.server == Server::Off || wanted != self.buffer && is_free {
            return self.start(wanted, steps);
        }
        if self.cost.is_none() && !replace(&mut run.asked_cost, true) {
            let to = To::Before(run.number);
            return steps.call("GET", self.own_path(), None, to);
        }
        run.is_sent = true;
        let prompt = take(&mut run.prompt);
        self.submit(&prompt, steps);
    }

    fn own_path(&self) -> String {
        self.path("").trim_end_matches('/').into()
    }

    fn submit(&mut self, prompt: &Value, steps: &mut Steps) {
        let texts: Vec<_> = list(prompt).filter_map(|block| block["text"].as_str()).collect();
        let text = texts.join("\n");
        let file = |block: &Value| {
            let (mime, data) = (block["mimeType"].as_str()?, block["data"].as_str()?);
            Some(json!({ "uri": format!("data:{mime};base64,{data}") }))
        };
        let files: Vec<_> = list(prompt).filter_map(file).collect();
        let slash =
            text.trim().strip_prefix('/').map(|rest| rest.split_once(char::is_whitespace).unwrap_or((rest, "")));
        let compacts = matches!(slash, Some(("compact", _)));
        let (part, body) = match slash {
            Some(("compact", _)) => ("compact", json!({})),
            Some((name, rest)) if self.controls.has_command(name) => {
                ("command", json!({ "name": name, "text": rest.trim_start(), "files": files, "delivery": "steer" }))
            }
            Some(_) | None => ("prompt", json!({ "text": text, "files": files, "delivery": "steer" })),
        };
        let path = self.path(part);
        if let Some(run) = &mut self.run {
            run.in_flight = true;
            run.compacts |= compacts;
            steps.call("POST", path, Some(body), To::Admission(run.number));
        }
    }

    /// Adds words to the prompt that runs. Without one, they are for the next.
    pub(super) fn steer(&mut self, request: Value, prompt: &Value, steps: &mut Steps) {
        match self.run.as_mut().filter(|run| run.is_sent && !run.is_stopped) {
            Some(run) if run.in_flight => run.steers.push_back((request, prompt.clone())),
            Some(run) => {
                run.steer = Some(request);
                self.submit(prompt, steps);
            }
            None => not_taken(&request, steps),
        }
    }

    /// The server has the words, or does not take them.
    pub(super) fn admitted(&mut self, prompt: u64, result: Result<Value, Fault>, steps: &mut Steps) {
        let Some(run) = self.run.as_mut().filter(|run| run.number == prompt) else { return };
        run.in_flight = false;
        let steer = run.steer.take();
        let is_first = steer.is_none();
        let named = result.and_then(|told| match told["data"]["id"].as_str().filter(|id| !id.is_empty()) {
            Some(id) => Ok(Some(id.to_string())),
            // A command has no name there.
            None if told.is_null() => Ok(None),
            None => {
                let message = "OpenCode prompt response data.id must be a nonempty inbox ID".into();
                Err(Fault { code: -32603, message, data: Value::Null })
            }
        });
        match (named, steer) {
            (Err(fault), None) => return self.give_up(&fault, steps),
            (Err(fault), Some(request)) => steps.fail(&request, &fault),
            (Ok(id), steer) => {
                run.inbox.extend(id);
                run.is_admitted = true;
                if let Some(request) = steer {
                    answer(&mut steps.out, &request, json!({ "outcome": "steered" }));
                }
            }
        }
        for event in take(&mut run.held) {
            self.draw(&event, steps);
        }
        let path = self.path("interrupt");
        let Some(run) = self.run.as_mut().filter(|run| run.number == prompt) else { return };
        if run.is_stopped {
            // The first time, it may have come before the words.
            if is_first {
                steps.call("POST", path, Some(json!({})), To::Nothing);
            }
        } else if let Some((request, words)) = run.steers.pop_front() {
            run.steer = Some(request);
            self.submit(&words, steps);
        }
    }

    pub(super) fn stop(&mut self, steps: &mut Steps) {
        let path = self.path("interrupt");
        let Some(run) = &mut self.run else { return };
        if replace(&mut run.is_stopped, true) {
            return;
        }
        take(&mut run.steers).iter().for_each(|(request, _)| not_taken(request, steps));
        if run.is_sent {
            return steps.call("POST", path, Some(json!({})), To::Nothing);
        }
        if let Some(run) = self.run.take() {
            answer(&mut steps.out, &run.request, json!({ "stopReason": "cancelled" }));
        }
    }

    /// The prompt never reached the server.
    pub(super) fn give_up(&mut self, fault: &Fault, steps: &mut Steps) {
        if let Some(run) = self.run.take() {
            run.steers.iter().for_each(|(request, _)| not_taken(request, steps));
            steps.fail(&run.request, fault);
        }
    }

    /// The tokens of a step fill the window by as many.
    pub(super) fn counts(&mut self, told: &Value, steps: &mut Steps) {
        let tokens = Tokens::of(told);
        if let Some(run) = &mut self.run {
            run.tokens.0.iter_mut().zip(tokens.0).for_each(|(all, more)| *all += more);
        }
        if tokens.total() > 0 {
            let (used, size) = (tokens.total(), self.controls.window());
            self.tell(json!({ "sessionUpdate": "usage_update", "used": used, "size": size }), steps);
        }
    }

    pub(super) fn is_stopping(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.is_stopped)
    }

    /// It was interrupted after it was asked to stop, whatever is left in the inbox. Before the server had the words, it
    /// says that of what ran before.
    pub(super) fn interrupted(&mut self, steps: &mut Steps) {
        if self.run.as_ref().is_some_and(|run| run.is_admitted) {
            self.finish(End { is_cancelled: true, ..End::default() }, false, steps);
        }
    }

    pub(super) fn begins(&mut self) {
        if let Some(run) = &mut self.run {
            run.end = None;
        }
    }

    /// Words left the inbox: the model has them, or nobody will.
    pub(super) fn leaves_inbox(&mut self, id: &str, is_delivered: bool, steps: &mut Steps) {
        let Some(run) = &mut self.run else { return };
        run.inbox.remove(id);
        if is_delivered {
            // What answers them ends later.
            run.end = None;
        } else if run.inbox.is_empty()
            && let Some(end) = run.end.take()
        {
            self.finish(end, false, steps);
        }
    }

    pub(super) fn ends(&mut self, end: End, steps: &mut Steps) {
        match &mut self.run {
            Some(run) if !run.inbox.is_empty() => run.end = Some(end),
            Some(_) => self.finish(end, false, steps),
            None => {}
        }
    }

    /// Ends the prompt once it is known what it cost, and once the server says that it stopped, if it is to be `cut`.
    pub(super) fn finish(&mut self, mut end: End, cut: bool, steps: &mut Steps) {
        let Some(run) = self.run.take() else { return };
        let Run { number, request, steer, steers, is_stopped, failure, tokens, .. } = run;
        steer.iter().chain(steers.iter().map(|(request, _)| request)).for_each(|request| not_taken(request, steps));
        if is_stopped {
            end = End { is_cancelled: true, ..End::default() };
        } else {
            end.error = end.error.or(failure);
        }
        self.leave_asks(steps);
        self.work.ends(!end.is_cancelled && end.error.is_none());
        self.show_work(steps);
        let counts = Tokens::NAMES.iter().zip(tokens.0).map(|(name, count)| (name.to_string(), json!(count)));
        let mut usage: Value = counts.collect::<serde_json::Map<_, _>>().into();
        usage["totalTokens"] = json!(tokens.total());
        self.ending = Some(Ending { number, request, end, usage, waits: 1 + u8::from(cut) });
        if cut {
            steps.call("POST", self.path("interrupt"), Some(json!({})), To::Interrupted(number));
        }
        let (path, to) = (self.own_path(), To::Cost(number));
        let call = Call { method: "GET", path, body: None, to, after: Duration::ZERO, patience: LAST_PATIENCE };
        steps.todo.push(Do::Call(call));
    }

    pub(super) fn costs(&mut self, prompt: u64, told: Result<Value, Fault>, steps: &mut Steps) {
        let before = self.cost;
        self.cost = told.ok().and_then(|told| cost(&told["data"]));
        if let (Some(ending), Some(before), Some(after)) = (&mut self.ending, before, self.cost) {
            ending.usage["cost"] = json!((after - before).max(0.0));
        }
        self.closes(prompt, steps);
    }

    pub(super) fn closes(&mut self, prompt: u64, steps: &mut Steps) {
        let Some(ending) = self.ending.as_mut().filter(|ending| ending.number == prompt) else { return };
        ending.waits -= 1;
        if ending.waits > 0 {
            return;
        }
        let Some(Ending { request, end, usage, .. }) = self.ending.take() else { return };
        match end.error {
            Some(message) => {
                let data = json!({ "usage": usage, "limit": end.limit });
                steps.fail(&request, &Fault { code: -32603, message, data });
            }
            None => {
                let reason = if end.is_cancelled { "cancelled" } else { "end_turn" };
                answer(&mut steps.out, &request, json!({ "stopReason": reason, "usage": usage }));
            }
        }
    }
}

fn not_taken(request: &Value, steps: &mut Steps) {
    answer(&mut steps.out, request, json!({ "outcome": "promptRequired" }));
}

/// The kind of an event, and what it says.
pub fn parts(event: &Value) -> (&str, &Value) {
    (words(&event["type"]), &event["data"])
}
