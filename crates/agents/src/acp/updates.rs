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
        let is_open = is_own && self.state >= State::Preparing;
        let answers = self.state >= State::Answering;
        match words(&update["sessionUpdate"]) {
            "available_commands_update" => out.event(Event::Commands(commands(update))),
            "usage_update" => {
                self.meter.costs(&update["cost"]);
                // Some say none after a prompt that failed or was stopped.
                if let Some(tokens) = update["used"].as_u64().filter(|tokens| *tokens > 0 && is_open) {
                    let window = update["size"].as_u64().filter(|size| *size > 0);
                    out.event(Event::Context { tokens, window, breakdown: None });
                }
            }
            // The answer that opens a conversation says its mode after this.
            "current_mode_update" if is_own => self.controls.moved(update, out),
            "agent_message_chunk" | "agent_thought_chunk" if !answers || said.is_empty() => {}
            "agent_message_chunk" if is_own => self.say(said, text(&update["messageId"]), out),
            "agent_message_chunk" => {
                self.release(out);
                out.event(Event::Text(said.into()));
            }
            "agent_thought_chunk" => {
                self.release(out);
                out.event(Event::Thinking(said.into()));
            }
            "plan" if answers => {
                let steps = list(&update["entries"]).enumerate();
                out.event(Event::Tasks(steps.map(|step| task(step, "content")).collect()));
            }
            _ if !is_open => {}
            // What runs beside the conversation goes on without a prompt.
            "session_info_update" if answers || update["_meta"]["opencode/background"].is_array() => {
                self.agent.news(&update["_meta"]).into_iter().for_each(|event| out.event(event))
            }
            "config_option_update" => self.controls.changed(update),
            "compaction_update" => {
                let failed = self.compaction(update, out);
                self.failed = self.failed.take().or(failed.filter(|_| self.compacts));
            }
            "tool_call" | "tool_call_update" => self.call(update, answers, out),
            _ => {}
        }
        if answers {
            self.ending.stirs();
        }
    }

    /// A call, of this prompt or of one before.
    fn call(&mut self, told: &Value, answers: bool, out: &mut Out) {
        self.work.note(told, out);
        if !answers {
            return;
        }
        self.message = None;
        // What it adds to a call may come after its last words.
        if told["sessionUpdate"] == "tool_call" {
            self.release(out);
        }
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
        let last = self.message.replace(message.clone());
        if self.agent == Agent::Antigravity {
            return self.output.say(said, out);
        }
        // Two messages in a row are two paragraphs.
        if last.is_some_and(|last| last != message) {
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
