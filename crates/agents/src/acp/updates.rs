//! What the agent says of a conversation as it goes.

use super::{Acp, Agent, State};
use crate::{
    Event, Out,
    read::{list, string, task, text, words},
};
use api::threads;
use serde_json::Value;

impl Acp {
    pub(super) fn update(&mut self, params: &Value, out: &mut Out) {
        let update = &params["update"];
        let said = words(&update["content"]["text"]);
        // Another conversation is that of a subagent. What comes before this one is open was said before.
        let is_own = params["sessionId"].is_string() && params["sessionId"].as_str() == self.session.resume.as_deref();
        let is_open = is_own && self.state > State::Preparing || is_own && self.is_set_up();
        let answers = self.state >= State::Answering && is_own;
        match words(&update["sessionUpdate"]) {
            "available_commands_update" => out.event(Event::Commands(commands(update))),
            "usage_update" => {
                self.meter.costs(&update["cost"]);
                // Some say none after a prompt that failed or was stopped.
                if let Some(tokens) = update["used"].as_u64().filter(|tokens| *tokens > 0 && is_open) {
                    out.event(Event::Context { tokens, window: update["size"].as_u64().filter(|size| *size > 0) });
                }
            }
            _ if !is_open => {}
            "config_option_update" => self.controls.changed(update),
            "current_mode_update" => self.controls.moved(update),
            "compaction_update" => {
                let failed = self.compaction(update, out);
                self.failed = self.failed.take().or(failed.filter(|_| self.compacts));
            }
            "tool_call" | "tool_call_update" => self.call(update, answers, out),
            _ if !answers => {}
            "agent_message_chunk" | "agent_thought_chunk" if said.is_empty() => {}
            "agent_message_chunk" => self.say(said, text(&update["messageId"]), out),
            "agent_thought_chunk" => {
                self.release(out);
                out.event(Event::Thinking(said.into()));
            }
            "plan" => {
                let steps = list(&update["entries"]).enumerate();
                out.event(Event::Tasks(steps.map(|step| task(step, "content")).collect()));
            }
            "session_info_update" => self.agent.news(&update["_meta"]).into_iter().for_each(|event| out.event(event)),
            _ => {}
        }
        if answers {
            self.ending.stirs();
        }
    }

    /// Whether the conversation is open, and the agent only has its controls to change.
    fn is_set_up(&self) -> bool {
        self.state == State::Preparing && self.session.resume.is_some() && !self.todo.is_empty() | self.again.is_some()
    }

    /// A call, of this prompt or of one before.
    fn call(&mut self, told: &Value, answers: bool, out: &mut Out) {
        self.work.note(told, out);
        if !answers {
            return;
        }
        self.release(out);
        self.cards.update(told, self.agent, out);
        let id = text(&told["toolCallId"]);
        self.permitted.remove(&id);
        if self.agent.launches(told) {
            self.launches.insert(id);
        } else if told["status"] == "failed" || told["_meta"]["is_mcp_tool_call"] == true {
            self.launches.remove(&id);
        }
    }

    fn say(&mut self, said: &str, message: String, out: &mut Out) {
        if self.agent == Agent::Antigravity {
            return self.output.say(said, out);
        }
        // Two messages in a row are two paragraphs.
        if self.message.replace(message.clone()).is_some_and(|last| last != message) {
            out.event(Event::Text("\n\n".into()));
        }
        out.event(Event::Text(said.into()));
    }

    /// Something follows the text: what was held back of it is no failure.
    pub(super) fn release(&mut self, out: &mut Out) {
        self.message = None;
        self.output.release(out);
    }
}

fn commands(update: &Value) -> Vec<threads::Command> {
    let text = |value: &Value| string(value).filter(|text| !text.is_empty());
    let command = |told: &Value| {
        let (description, hint) = (text(&told["description"]), text(&told["input"]["hint"]));
        Some(threads::Command { name: text(&told["name"])?, description, hint })
    };
    list(&update["availableCommands"]).filter_map(command).collect()
}
