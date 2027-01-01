//! What Claude Code asks before it goes on: a permission, or questions of its own.

use super::Claude;
use crate::{
    About, Ask, Event, Out, Reply,
    command::{LATER, in_words},
    read::{list, string, words},
};
use api::{questions::QuestionOption, threads::PermissionMode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const DENIED: &str = "Denied in Boite";
const QUESTIONS: &str = "AskUserQuestion";

/// A request nobody answered yet.
#[derive(Debug, Serialize, Deserialize)]
pub struct Asked {
    tool: String,
    input: Value,
    /// The answers to its questions so far. They are asked one at a time.
    answers: Vec<String>,
    /// A subagent asks, which no message reaches.
    #[serde(default)]
    is_helper: bool,
}

impl Claude {
    pub(super) fn asked(&mut self, line: &Value, out: &mut Out) {
        let (Some(id), request) = (line["request_id"].as_str(), &line["request"]) else { return };
        if request["subtype"] == "hook_callback" {
            let answer = self.hooked(id, words(&request["callback_id"]), &request["input"], out);
            return answer.map_or((), |answer| decide(id, &answer, out));
        }
        if request["subtype"] != "can_use_tool" {
            let error = json!({ "subtype": "error", "request_id": id, "error": "Boite does not do this" });
            return out.send(&json!({ "type": "control_response", "response": error }));
        }
        let is_helper = request["agent_id"].is_string();
        let (tool, input) = (request["tool_name"].as_str().unwrap_or_default().to_string(), request["input"].clone());
        if tool == QUESTIONS {
            let asked = Asked { tool, input, answers: vec![], is_helper };
            asked.next(id, out);
            self.asks.insert(id.into(), asked);
            self.check_room(out);
            return;
        }
        if self.turn.as_ref().is_none_or(|turn| turn.interrupted) {
            return deny(id, DENIED, out);
        }
        if self.mode == PermissionMode::Yolo {
            return allow(id, input, out);
        }
        // A check of its own, which no rule may cover. The hooks and the rules of the person ask as anywhere.
        let is_checked = request["suppress_always_allow_rule"] == true;
        if self.mode == PermissionMode::BypassPermissions && is_checked && request["matched_ask_rule"].is_null() {
            let reason = plain(words(&request["decision_reason"]));
            let reason = Some(reason.trim()).filter(|reason| !reason.is_empty());
            let reason = reason.unwrap_or("a Claude Code safety check");
            let message = format!(
                "Not run: Claude Code asks for approval here ({reason}), and this thread runs in Auto, where nobody \
                 is asked. Do the same thing in a form that needs no approval."
            );
            return deny(id, &message, out);
        }
        let said = |field: &str| string(&request[field]);
        let description = said("title").or_else(|| said("description"));
        let path = file(&tool, &input).filter(|_| !is_checked);
        let about = About::Permission { tool: tool.clone(), input: input.clone(), description, path };
        out.event(Event::Ask(Box::new(Ask { id: id.into(), about })));
        self.asks.insert(id.into(), Asked { tool, input, answers: vec![], is_helper });
        self.check_room(out);
    }

    pub(super) fn answer(&mut self, ask: &str, reply: Reply, out: &mut Out) {
        let id = ask.split_once('/').map_or(ask, |(id, _)| id);
        let Some(mut asked) = self.asks.remove(id) else { return };
        match reply {
            // The core remembers what is always allowed, and asks no more.
            Reply::Allow { .. } => allow(id, asked.input, out),
            Reply::Deny | Reply::Skipped => deny(id, DENIED, out),
            reply @ (Reply::Answered(_) | Reply::Later) => {
                asked.take(reply);
                if asked.next(id, out) {
                    self.asks.insert(id.into(), asked);
                } else {
                    allow(id, asked.answered(), out);
                }
            }
        }
        self.check_room(out);
    }

    pub(super) fn withdrawn(&mut self, id: &str, out: &mut Out) {
        if let Some(asked) = self.asks.remove(id) {
            out.event(Event::Withdraw(asked.name(id)));
        }
        if let Some(turn) = &mut self.turn {
            turn.held.take_if(|held| held.is(id));
        }
        if let Some(waiting) = &mut self.gate {
            waiting.retain(|held| held != id);
        }
        self.check_room(out);
    }
}

/// The one file that a call reaches.
fn file(tool: &str, input: &Value) -> Option<String> {
    match tool {
        "Read" | "Write" | "Edit" | "MultiEdit" => string(&input["file_path"]),
        "NotebookEdit" => string(&input["notebook_path"]),
        _ => None,
    }
}

/// Without what colours it in a terminal.
fn plain(text: &str) -> String {
    let mut pieces = text.split("\u{1b}[");
    let first = pieces.next().unwrap_or_default().to_string();
    pieces.fold(first, |told, piece| {
        let rest = piece.trim_start_matches(|letter: char| letter.is_ascii_digit() || letter == ';');
        told + rest.strip_prefix(|letter: char| letter.is_ascii_alphabetic()).unwrap_or(rest)
    })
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
        let options = list(&question["options"]).zip(1..).map(|(option, number)| {
            let label = string(&option["label"]).unwrap_or_default();
            QuestionOption { id: number.to_string(), label, description: string(&option["description"]) }
        });
        let about = About::Question {
            text: string(&question["question"]).unwrap_or_default(),
            options: options.collect(),
            allow_text: true,
            multiple: question["multiSelect"] == true,
            waits: self.is_helper,
        };
        out.event(Event::Ask(Box::new(Ask { id: self.name(id), about })));
        true
    }

    fn take(&mut self, reply: Reply) {
        let Some(question) = self.question() else { return };
        let Reply::Answered(answer) = reply else { return self.answers.push(LATER.into()) };
        let label = |id: &String| {
            let option = question["options"].get(id.parse::<usize>().ok()?.checked_sub(1)?)?;
            string(&option["label"])
        };
        let mut said = answer.option_ids.iter().filter_map(label).collect::<Vec<_>>();
        said.extend(in_words(&answer).filter(|text| !text.is_empty()));
        self.answers.push(said.join(", "));
    }

    /// The input with the answers, each under the text of its question.
    fn answered(self) -> Value {
        let mut input = self.input;
        let questions = list(&input["questions"]);
        let texts = questions.map(|question| question["question"].as_str().unwrap_or_default().to_string());
        input["answers"] = texts.zip(self.answers.into_iter().map(Value::from)).collect::<Map<_, _>>().into();
        input
    }
}

fn allow(id: &str, input: Value, out: &mut Out) {
    decide(id, &json!({ "behavior": "allow", "updatedInput": input }), out);
}

fn deny(id: &str, message: &str, out: &mut Out) {
    decide(id, &json!({ "behavior": "deny", "message": message }), out);
}

pub(super) fn decide(id: &str, decision: &Value, out: &mut Out) {
    let response = json!({ "subtype": "success", "request_id": id, "response": decision });
    out.send(&json!({ "type": "control_response", "response": response }));
}
