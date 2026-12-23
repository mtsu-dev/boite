//! What the server says of the conversation, drawn in the words of the protocol.

use super::{
    Bridge, Steps,
    content::{documents, failure, said},
    limit::spent,
    run::{End, parts},
};
use crate::read::{text, words};
use serde_json::{Value, json};
use std::mem::take;

impl Bridge {
    pub fn event(&mut self, event: Value, steps: &mut Steps) {
        let (kind, data) = parts(&event);
        if kind == "model.updated" {
            self.has_read(steps);
        }
        self.work.note(kind, data, &self.conversation, self.run.is_some());
        self.show_work(steps);
        let is_own = !self.conversation.is_empty() && data["sessionID"] == *self.conversation;
        if is_own {
            match kind {
                // The next step after a summary says what is left. The one before it measured what was there.
                "session.step.ended" | "session.step.failed" => return self.counts(&data["tokens"], steps),
                "session.compaction.ended" => self.compacted(steps),
                "session.execution.interrupted" if self.is_stopping() => return self.interrupted(steps),
                _ => {}
            }
        }
        match &mut self.run {
            Some(run) if run.in_flight => run.held.push(event),
            Some(_) => self.draw(&event, steps),
            None => _ = self.asks_for(&event, steps),
        }
    }

    /// Tells an event of the conversation, or of a subagent that asks or does something.
    pub(super) fn draw(&mut self, event: &Value, steps: &mut Steps) {
        if self.asks_for(event, steps) {
            return;
        }
        let (kind, data) = parts(event);
        let session = words(&data["sessionID"]);
        let is_call = kind.starts_with("session.tool.");
        if session != self.conversation && !(is_call && self.work.is_child(session)) {
            return;
        }
        let Some(run) = &self.run else { return };
        let error = || Some(text(&data["error"]["message"])).filter(|message| !message.is_empty());
        match kind {
            "session.execution.started" => self.begins(),
            "session.inbox.delivered" => self.leaves_inbox(words(&data["inboxID"]), true, steps),
            "session.inbox.cancelled" => self.leaves_inbox(words(&data["inboxID"]), false, steps),
            "session.execution.succeeded" => self.ends(End::default(), steps),
            "session.execution.interrupted" => self.ends(End { is_cancelled: true, ..End::default() }, steps),
            "session.execution.failed" => {
                let error_text = error().unwrap_or_else(|| "OpenCode execution failed".into());
                let limit = spent(&data["error"]);
                self.ends(End { error: Some(error_text), limit, ..End::default() }, steps);
            }
            "session.compaction.ended" if run.compacts => self.ends(End::default(), steps),
            "session.compaction.failed" => {
                let message = error().unwrap_or_else(|| "OpenCode compaction failed".into());
                let is_whole = run.compacts;
                let id = self.compacting.take().unwrap_or_default();
                let told = json!({ "sessionUpdate": "compaction_update", "compactionId": id, "status": "failed" });
                self.tell(told, steps);
                if is_whole {
                    self.ends(End { error: Some(message), ..End::default() }, steps);
                }
            }
            _ if run.is_stopped => {}
            "session.compaction.started" => {
                let id = self.compaction();
                self.compacting = Some(id.clone());
                let told = json!({ "sessionUpdate": "compaction_update", "compactionId": id, "status": "in_progress" });
                self.tell(told, steps);
            }
            "session.retry.scheduled" => {
                let message = error().unwrap_or_else(|| "OpenCode retries the request".into());
                self.retries(message, &data["error"], steps);
            }
            "session.text.delta" => self.says("agent_message_chunk", data, steps),
            "session.reasoning.delta" => self.says("agent_thought_chunk", data, steps),
            _ if is_call => self.call(kind, data, steps),
            _ => {}
        }
    }

    fn says(&self, kind: &str, data: &Value, steps: &mut Steps) {
        let (content, message) = (&said(words(&data["delta"]))["content"], &data["assistantMessageID"]);
        self.tell(json!({ "sessionUpdate": kind, "content": content, "messageId": message }), steps);
    }

    fn call(&mut self, kind: &str, data: &Value, steps: &mut Steps) {
        let id = words(&data["id"]);
        let update = match kind {
            "session.tool.input.started" => {
                let name = text(&data["name"]);
                self.calls.insert(id.into(), (name.clone(), json!({})));
                json!({ "sessionUpdate": "tool_call", "toolCallId": id, "name": name, "title": name, "status": "pending",
                    "rawInput": {} })
            }
            "session.tool.called" => {
                let call = self.calls.entry(id.into()).or_insert_with(|| {
                    let name = text(&data["name"]);
                    (if name.is_empty() { "tool".into() } else { name }, Value::Null)
                });
                call.1 = data["input"].clone();
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "name": call.0, "rawInput": call.1,
                    "status": "in_progress" })
            }
            "session.tool.success" => {
                let content = documents(&data["content"], &data["metadata"], &self.cwd, self.read);
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": "completed",
                    "content": content })
            }
            "session.tool.failed" => {
                let mut content = documents(&data["content"], &Value::Null, &self.cwd, self.read);
                content.push(failure(&data["error"]));
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed", "content": content })
            }
            _ => return,
        };
        self.tell(update, steps);
    }

    /// OpenCode asks again for a quota that is spent, for hours and with nothing to show. The prompt ends instead, and
    /// goes on when the quota is back.
    fn retries(&mut self, message: String, error: &Value, steps: &mut Steps) {
        match spent(error) {
            Some(limit) => {
                self.finish(End { error: Some(message), limit: Some(limit), ..End::default() }, true, steps);
            }
            None => {
                let retry = json!({ "opencode/retry": { "error": { "message": message } } });
                self.tell(json!({ "sessionUpdate": "session_info_update", "_meta": retry }), steps);
            }
        }
    }

    fn compaction(&mut self) -> String {
        self.compactions += 1;
        format!("opencode-{}", self.compactions)
    }

    /// The conversation was summed up, in a prompt or between two.
    fn compacted(&mut self, steps: &mut Steps) {
        let id = take(&mut self.compacting).unwrap_or_else(|| self.compaction());
        self.tell(json!({ "sessionUpdate": "compaction_update", "compactionId": id, "status": "completed" }), steps);
    }

    pub(super) fn show_work(&mut self, steps: &mut Steps) {
        if let Some(all) = self.work.news() {
            let meta = json!({ "opencode/background": all });
            self.tell(json!({ "sessionUpdate": "session_info_update", "_meta": meta }), steps);
        }
    }
}
