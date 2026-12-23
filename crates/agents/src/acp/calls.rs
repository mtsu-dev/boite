//! The calls of a turn: their cards, and what the agent asks the person before it runs one.

use super::{Acp, Agent, State};
use crate::{
    About, Ask, Event, Out, Reply,
    read::{list, string, text},
    rpc::answer,
};
use api::{
    messages::{Document, Tool, ToolStatus},
    questions::QuestionOption,
    steps::Deed,
    threads::PermissionMode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Each call by its id, `None` once it has ended.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Cards(BTreeMap<String, Option<Card>>);

#[derive(Debug, Default, Serialize, Deserialize)]
struct Card {
    tool: Tool,
    documents: Vec<Document>,
    /// Its tool has a name. Otherwise its title stands for one, and changes.
    named: bool,
}

impl Cards {
    /// The card goes out whole, except for the text a call produces while it runs, which goes out as it grows.
    pub fn update(&mut self, told: &Value, agent: Agent, out: &mut Out) {
        let id = text(&told["toolCallId"]);
        let tool = Tool { name: id.clone(), ..Tool::default() };
        let entry = self.0.entry(id.clone()).or_insert_with(|| Some(Card { tool, ..Card::default() }));
        let Some(card) = entry else { return };
        let before = card.show();
        card.change(told, agent);
        let after = card.show();
        if after.status != ToolStatus::Running {
            *entry = None;
        }
        match more(&before, &after) {
            Some("") => {}
            Some(text) => out.event(Event::Output { tool_id: id, text: text.into() }),
            None => out.event(Event::Tool(Box::new(after))),
        }
    }
}

impl Card {
    fn change(&mut self, told: &Value, agent: Agent) {
        let Self { tool, documents, named } = self;
        tool.tool_id = text(&told["toolCallId"]);
        if let Some(name) = told["name"].as_str() {
            (tool.name, *named) = (name.into(), true);
        } else if let Some(title) = told["title"].as_str().filter(|_| !*named) {
            tool.name = title.into();
        }
        if !told["rawInput"].is_null() {
            tool.input = agent.input(&told["rawInput"]);
        }
        if !told["rawOutput"].is_null() {
            tool.output = agent.output(&told["rawOutput"]);
        }
        if told["content"].is_array() {
            *documents = list(&told["content"]).filter_map(document).collect();
        }
        // What a command is for is read in it.
        tool.deed = match told["kind"].as_str() {
            Some("read") => Some(Deed::Read),
            Some("search") => Some(Deed::Search),
            Some("fetch") => Some(Deed::Web),
            Some("edit" | "delete" | "move") => Some(Deed::Edit),
            _ => tool.deed,
        };
        tool.status = match told["status"].as_str() {
            Some("completed") => ToolStatus::Done,
            Some("failed") => ToolStatus::Error,
            _ => ToolStatus::Running,
        };
    }

    /// What it looks like now. Its text is its output, when the agent gives it no other.
    fn show(&self) -> Tool {
        let mut tool = Tool { documents: self.documents.clone(), ..self.tool.clone() };
        if tool.output.is_none() {
            let mut texts = vec![];
            tool.documents.retain(|document| match document {
                Document::Markdown { text, .. } => {
                    texts.push(text.clone());
                    false
                }
                Document::Diff { .. } | Document::Image { .. } => true,
            });
            tool.output = (!texts.is_empty()).then(|| texts.join("\n"));
        }
        tool
    }
}

/// What the output has more than before, when nothing else changed.
fn more<'a>(before: &Tool, after: &'a Tool) -> Option<&'a str> {
    let same = Tool { output: after.output.clone(), ..before.clone() } == *after;
    let (before, after) = (before.output.as_deref(), after.output.as_deref());
    after.unwrap_or_default().strip_prefix(before.unwrap_or_default()).filter(|_| same)
}

fn document(told: &Value) -> Option<Document> {
    let text = |name: &str| text(&told[name]);
    Some(match told["type"].as_str()? {
        "content" => return document(&told["content"]),
        "text" => Document::Markdown { title: None, text: text("text") },
        "image" => Document::Image { mime_type: text("mimeType"), data: text("data"), alt: None },
        "diff" => Document::Diff { path: text("path"), old_text: text("oldText"), new_text: text("newText") },
        _ => return None,
    })
}

impl Acp {
    pub(super) fn permission(&mut self, id: Value, params: &Value, out: &mut Out) {
        let (call, options) = (&params["toolCall"], &params["options"]);
        let (name, title) = (text(&call["toolCallId"]), string(&call["title"]));
        let question = self.agent.is_question(&name);
        if self.state != State::Answering {
            return decide(&id, Value::Null, out);
        }
        if self.session.permission_mode == PermissionMode::Yolo && !question {
            return decide(&id, pick(options, ["allow_once", "allow_always"]), out);
        }
        let about = if question {
            let option =
                |it: &Value| QuestionOption { id: text(&it["optionId"]), label: text(&it["name"]), description: None };
            let options = list(options).map(option).collect();
            About::Question { text: title.unwrap_or_default(), options, allow_text: false, multiple: false }
        } else {
            let tool = string(&call["name"]).or(title.clone()).unwrap_or(name);
            About::Permission { tool, input: call["rawInput"].clone(), description: title, path: None }
        };
        self.release(out);
        let ask = id.to_string();
        self.asks.insert(ask.clone(), (id, options.clone()));
        out.event(Event::Ask(Box::new(Ask { id: ask, about })));
    }

    pub(super) fn reply(&mut self, ask: &str, reply: Reply, out: &mut Out) {
        let Some((id, options)) = self.asks.remove(ask) else { return };
        let option = match reply {
            Reply::Allow { always: false } => pick(&options, ["allow_once", "allow_always"]),
            Reply::Allow { always: true } => pick(&options, ["allow_always", "allow_once"]),
            Reply::Deny => pick(&options, ["reject_once", "reject_always"]),
            Reply::Answered(answer) => json!(answer.option_ids.first()),
            Reply::Skipped => Value::Null,
        };
        decide(&id, option, out);
    }
}

/// The first answer of these kinds, the first kind before the other.
fn pick(options: &Value, kinds: [&str; 2]) -> Value {
    let of = |kind| list(options).find(|option| option["kind"] == kind);
    kinds.into_iter().find_map(of).map(|option| option["optionId"].clone()).unwrap_or_default()
}

pub fn decide(id: &Value, option: Value, out: &mut Out) {
    let outcome = match option {
        Value::Null => json!({ "outcome": "cancelled" }),
        option => json!({ "outcome": "selected", "optionId": option }),
    };
    answer(out, id, json!({ "outcome": outcome }));
}
