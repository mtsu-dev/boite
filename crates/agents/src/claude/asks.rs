//! What Claude Code asks before it goes on: a permission, or questions of its own.

use super::Claude;
use crate::{About, Ask, Event, Out, Reply};
use api::{
    questions::{QuestionAnswer, QuestionOption},
    threads::PermissionMode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const DENIED: &str = "Denied in Boite";
const QUESTIONS: &str = "AskUserQuestion";

/// A request nobody answered yet.
#[derive(Debug, Serialize, Deserialize)]
pub struct Asked {
    tool: String,
    input: Value,
    /// The rules it offers to go by from now on.
    rules: Vec<Value>,
    /// The answers to its questions so far. They are asked one at a time.
    answers: Vec<String>,
}

impl Claude {
    pub(super) fn asked(&mut self, line: &Value, out: &mut Out) {
        let (Some(id), request) = (line["request_id"].as_str(), &line["request"]) else { return };
        if request["subtype"] != "can_use_tool" {
            let error = json!({ "subtype": "error", "request_id": id, "error": "Boite does not do this" });
            return out.send(&json!({ "type": "control_response", "response": error }));
        }
        let (tool, input) = (request["tool_name"].as_str().unwrap_or_default().to_string(), request["input"].clone());
        if tool == QUESTIONS {
            let asked = Asked { tool, input, rules: vec![], answers: vec![] };
            asked.next(id, out);
            self.asks.insert(id.into(), asked);
            return;
        }
        if self.mode == PermissionMode::Yolo || self.always.iter().any(|(name, same)| *name == tool && *same == input) {
            return allow(id, input, vec![], out);
        }
        if self.mode == PermissionMode::BypassPermissions && request["decision_reason_type"] == "safetyCheck" {
            let reason = request["decision_reason"].as_str().unwrap_or("a Claude Code safety check");
            let message = format!(
                "Not run: Claude Code asks for approval here ({reason}), and this thread runs in Auto, where nobody \
                 is asked. Do the same thing in a form that needs no approval."
            );
            return deny(id, &message, out);
        }
        let said = |field: &str| request[field].as_str().map(str::to_string);
        let description = said("title").or_else(|| said("description"));
        let about = About::Permission { tool: tool.clone(), input: input.clone(), description };
        out.event(Event::Ask(Box::new(Ask { id: id.into(), about })));
        // Its other offers change the mode of the whole thread, which is the person's to choose.
        let offers = request["permission_suggestions"].as_array().into_iter().flatten();
        let rules = offers.filter(|offer| offer["type"] == "addRules").cloned().map(|mut rule| {
            // It would write them in the person's project.
            rule["destination"] = "session".into();
            rule
        });
        self.asks.insert(id.into(), Asked { tool, input, rules: rules.collect(), answers: vec![] });
    }

    pub(super) fn answer(&mut self, ask: &str, reply: Reply, out: &mut Out) {
        let id = ask.split_once('/').map_or(ask, |(id, _)| id);
        let Some(mut asked) = self.asks.remove(id) else { return };
        match reply {
            Reply::Allow { always: false } => allow(id, asked.input, vec![], out),
            Reply::Allow { always: true } => {
                self.always.push((asked.tool, asked.input.clone()));
                allow(id, asked.input, asked.rules, out);
            }
            Reply::Deny | Reply::Skipped => deny(id, DENIED, out),
            Reply::Answered(answer) => {
                asked.take(answer);
                if asked.next(id, out) {
                    self.asks.insert(id.into(), asked);
                } else {
                    allow(id, asked.answered(), vec![], out);
                }
            }
        }
    }

    pub(super) fn withdrawn(&mut self, id: &str, out: &mut Out) {
        if let Some(asked) = self.asks.remove(id) {
            out.event(Event::Withdraw(asked.name(id)));
        }
    }
}

impl Asked {
    /// The question to answer now.
    fn question(&self) -> Option<&Value> {
        self.input["questions"].get(self.answers.len()).filter(|_| self.tool == QUESTIONS)
    }

    /// The request as the core knows it: each of its questions is a card.
    fn name(&self, id: &str) -> String {
        if self.question().is_some() { format!("{id}/{}", self.answers.len()) } else { id.into() }
    }

    /// Asks the next question, if there is one.
    fn next(&self, id: &str, out: &mut Out) -> bool {
        let Some(question) = self.question() else { return false };
        let text = |value: &Value| value.as_str().map(str::to_string);
        let options = question["options"].as_array().into_iter().flatten().zip(1..).map(|(option, number)| {
            let label = text(&option["label"]).unwrap_or_default();
            QuestionOption { id: number.to_string(), label, description: text(&option["description"]) }
        });
        let about = About::Question {
            text: text(&question["question"]).unwrap_or_default(),
            options: options.collect(),
            allow_text: true,
            multiple: question["multiSelect"] == true,
        };
        out.event(Event::Ask(Box::new(Ask { id: self.name(id), about })));
        true
    }

    fn take(&mut self, answer: QuestionAnswer) {
        let Some(question) = self.question() else { return };
        let label = |id: &String| {
            let option = question["options"].get(id.parse::<usize>().ok()?.checked_sub(1)?)?;
            option["label"].as_str().map(str::to_string)
        };
        let mut said = answer.option_ids.iter().filter_map(label).collect::<Vec<_>>();
        said.extend(answer.text.filter(|text| !text.is_empty()));
        self.answers.push(said.join(", "));
    }

    /// The input with the answers, each under the text of its question.
    fn answered(self) -> Value {
        let mut input = self.input;
        let questions = input["questions"].as_array().into_iter().flatten();
        let texts = questions.map(|question| question["question"].as_str().unwrap_or_default().to_string());
        input["answers"] = texts.zip(self.answers.into_iter().map(Value::from)).collect::<Map<_, _>>().into();
        input
    }
}

fn allow(id: &str, input: Value, rules: Vec<Value>, out: &mut Out) {
    decide(id, &json!({ "behavior": "allow", "updatedInput": input, "updatedPermissions": rules }), out);
}

fn deny(id: &str, message: &str, out: &mut Out) {
    decide(id, &json!({ "behavior": "deny", "message": message }), out);
}

fn decide(id: &str, decision: &Value, out: &mut Out) {
    let response = json!({ "subtype": "success", "request_id": id, "response": decision });
    out.send(&json!({ "type": "control_response", "response": response }));
}
