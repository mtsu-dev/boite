//! What OpenCode or one of its subagents asks the person: a permission, or a form with a question for each field.

use super::{Bridge, Steps, To, encode, run::parts};
use crate::{
    read::{list, string, text, words},
    rpc::notify,
};
use serde_json::{Map, Value, json};
use std::mem::take;

/// What an answer of Boite is for.
#[derive(Debug)]
pub enum Asked {
    Permission(String),
    /// The next field of a form.
    Field(String),
}

/// A form that is being filled in.
#[derive(Debug)]
pub struct Form {
    path: String,
    title: String,
    /// The model asks with its tool, in the conversation that a message reaches.
    is_models: bool,
    fields: Vec<Value>,
    at: usize,
    /// By the keys of the fields: the server checks them.
    answer: Map<String, Value>,
}

impl Bridge {
    /// Takes what is asked, and what is no longer. False for anything else.
    pub(super) fn asks_for(&mut self, event: &Value, steps: &mut Steps) -> bool {
        let (kind, data) = parts(event);
        let session = data["sessionID"].as_str().or(data["form"]["sessionID"].as_str()).unwrap_or_default();
        let is_known = session == self.conversation || self.work.is_child(session);
        match kind {
            "permission.asked" | "form.created" if !is_known => {}
            "permission.asked" => self.permission(session, data, steps),
            "permission.replied" => self.withdraw(words(&data["requestID"]), steps),
            "form.created" => {
                let form = &data["form"];
                let id = text(&form["id"]);
                let path = format!("/api/session/{}/form/{}", encode(session), encode(&id));
                let (title, fields) = (text(&form["title"]), list(&form["fields"]).cloned().collect());
                let is_models = form["metadata"]["kind"] == "question" && session == self.conversation;
                self.forms.insert(id.clone(), Form { path, title, is_models, fields, at: 0, answer: Map::new() });
                self.fill(&id, steps);
            }
            "form.cancelled" | "form.replied" => {
                let id = words(&data["id"]);
                self.forms.remove(id);
                self.withdraw(id, steps);
            }
            _ => return false,
        }
        true
    }

    fn permission(&mut self, session: &str, data: &Value, steps: &mut Steps) {
        let (id, call) = (text(&data["id"]), words(&data["source"]["id"]));
        let path = format!("/api/session/{}/permission/{}/reply", encode(session), encode(&id));
        let known = self.calls.get(call);
        let name = known.map_or(words(&data["action"]), |(name, _)| name);
        let input = known.map(|(_, input)| input).filter(|input| !input.is_null()).unwrap_or(&data["metadata"]);
        let title = string(&data["message"]).filter(|title| !title.is_empty());
        let number = if call.is_empty() { &id } else { call };
        let told = json!({ "toolCallId": number, "name": name, "title": title, "rawInput": input });
        let options = json!([{ "optionId": "once", "name": "Allow once", "kind": "allow_once" },
            { "optionId": "reject", "name": "Reject", "kind": "reject_once" }]);
        let params = json!({ "sessionId": self.conversation, "toolCall": told, "options": options });
        let to = Asked::Permission(id.clone());
        let number = self.rpc.ask(&mut steps.out, "session/request_permission", params, to);
        self.asks.insert(id, (number, path));
    }

    /// The person answered, or Boite did for them.
    pub(super) fn decided(&mut self, to: Asked, told: &Value, steps: &mut Steps) {
        let prompt = self.run.as_ref().map_or(0, |run| run.number);
        match to {
            Asked::Permission(id) => {
                if let Some((_, path)) = self.asks.remove(&id) {
                    let is_allowed = told["outcome"]["optionId"] == "once";
                    steps.call("POST", path, Some(decision(is_allowed)), To::Reply(prompt));
                }
            }
            Asked::Field(id) => {
                if self.asks.remove(&id).is_none() {
                    return;
                }
                if told["optionIds"].is_array() {
                    if let Some(form) = self.forms.get_mut(&id) {
                        form.take(told);
                        self.fill(&id, steps);
                    }
                } else if let Some(form) = self.forms.remove(&id) {
                    // Nobody fills it in, and whoever asked goes on without it.
                    steps.call("DELETE", form.path, None, To::Nothing);
                }
            }
        }
    }

    /// Asks for the next field that depends on nothing else, and sends the form after the last one.
    fn fill(&mut self, id: &str, steps: &mut Steps) {
        let Some(form) = self.forms.get_mut(id) else { return };
        while let Some(field) = form.fields.get(form.at) {
            let holds = |when: &Value| {
                let is_so = form.answer.get(words(&when["key"])).unwrap_or(&Value::Null) == &when["value"];
                is_so != (when["op"] == "neq")
            };
            if list(&field["when"]).all(holds) {
                if field["hidden"] != true {
                    let mut asked = form.question(field);
                    asked["sessionId"] = json!(self.conversation);
                    let number = self.rpc.ask(&mut steps.out, "_boite/question", asked, Asked::Field(id.into()));
                    self.asks.insert(id.into(), (number, form.path.clone()));
                    return;
                }
                if !field["default"].is_null() {
                    form.answer.insert(text(&field["key"]), field["default"].clone());
                }
            }
            form.at += 1;
        }
        let prompt = self.run.as_ref().map_or(0, |run| run.number);
        if let Some(form) = self.forms.remove(id) {
            let body = json!({ "answer": form.answer });
            steps.call("POST", format!("{}/reply", form.path), Some(body), To::Reply(prompt));
        }
    }

    fn withdraw(&mut self, id: &str, steps: &mut Steps) {
        if let Some((number, _)) = self.asks.remove(id) {
            notify(&mut steps.out, "$/cancel_request", json!({ "requestId": number }));
        }
    }

    /// The prompt is over: nobody sees any more what a subagent asked in it, which is not to wait for ever.
    pub(super) fn leave_asks(&mut self, steps: &mut Steps) {
        for (id, (_, path)) in take(&mut self.asks) {
            match self.forms.remove(&id) {
                Some(_) => steps.call("DELETE", path, None, To::Nothing),
                None => steps.call("POST", path, Some(decision(false)), To::Nothing),
            }
        }
    }
}

fn decision(is_allowed: bool) -> Value {
    json!({ "decision": if is_allowed { "once" } else { "reject" } })
}

/// Whether a field takes words of whoever answers, and not only its options.
fn is_open(field: &Value) -> bool {
    field["type"] != "boolean" && (field["custom"] == true || list(&field["options"]).next().is_none())
}

impl Form {
    fn question(&self, field: &Value) -> Value {
        let option = |id: &str, label: &str| json!({ "id": id, "label": if label.is_empty() { id } else { label } });
        let options: Vec<_> = if field["type"] == "boolean" {
            ["true", "false"].iter().map(|it| option(it, it)).collect()
        } else {
            list(&field["options"]).map(|it| option(words(&it["value"]), words(&it["label"]))).collect()
        };
        let title = if words(&field["title"]).is_empty() { words(&field["key"]) } else { words(&field["title"]) };
        let lines = [&*self.title, title, words(&field["description"]), words(&field["url"])];
        let lines: Vec<_> = lines.into_iter().filter(|line| !line.is_empty()).collect();
        let is_open = is_open(field);
        json!({ "text": lines.join("\n"), "options": options, "allowText": is_open,
            "multiple": field["type"] == "multiselect", "waits": !self.is_models || !is_open })
    }

    /// Writes down the answer to the field that was asked for, as what it is.
    fn take(&mut self, told: &Value) {
        let Some(field) = self.fields.get(self.at) else { return };
        let written = words(&told["text"]);
        let mut chosen: Vec<_> = list(&told["optionIds"]).map(words).collect();
        // Said to a model alone, in a field that takes any word: elsewhere it would stand for the answer.
        let note = words(&told["note"]);
        let is_noted = self.is_models && !note.is_empty() && is_open(field);
        let raw = if written.is_empty() { chosen.first().copied().unwrap_or_default() } else { written };
        let value = match words(&field["type"]) {
            "multiselect" => {
                chosen.extend(Some(written).filter(|written| !written.is_empty()));
                chosen.extend(is_noted.then_some(note));
                json!(chosen)
            }
            "boolean" => json!(raw == "true"),
            "number" | "integer" => {
                raw.trim().parse::<i64>().map_or_else(|_| json!(raw.trim().parse::<f64>().ok()), |whole| json!(whole))
            }
            _ if is_noted => json!(format!("{note}\n{raw}")),
            _ => json!(raw),
        };
        self.answer.insert(text(&field["key"]), value);
        self.at += 1;
    }
}
