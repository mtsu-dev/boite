//! The calls of a turn: their cards, and what the agent asks the person before it runs one.

use super::{Acp, Agent, State, antigravity};
use crate::{
    About, Ask, Event, Out, Reply,
    command::{BY_SCRIPT, LATER},
    read::{list, string, text, words},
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

/// As much of a text as a card keeps: it is written down, and sent again each time the call changes.
const LONGEST: usize = 64 * 1024;
const LARGEST_IMAGE: usize = 2 * 1024 * 1024;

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

    pub fn knows(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }

    /// Whether one of these still runs that the prompt before did not start. Antigravity never closes the launch of
    /// an agent, whose own files say whether that one works.
    pub fn runs_beside(&self, before: &[String]) -> bool {
        let runs = |card: &Card| card.tool.native_agents.is_none();
        self.0.iter().any(|(id, card)| card.as_ref().is_some_and(runs) && !before.contains(id))
    }
}

impl Card {
    fn change(&mut self, told: &Value, agent: Agent) {
        let Self { tool, documents, named } = self;
        tool.tool_id = text(&told["toolCallId"]);
        if let Some(name) = told["name"].as_str() {
            (tool.name, *named) = (name.into(), true);
        } else if let Some(title) = told["title"].as_str().filter(|_| !*named) {
            // The later titles of OpenCode 2 say what a call does, and the first one which tool it is.
            (tool.name, *named) = (title.into(), agent == Agent::OpenCode2);
        }
        let (input, output) = (&told["rawInput"], &told["rawOutput"]);
        if !input.is_null() {
            tool.input = agent.input(input, output);
        }
        if !output.is_null() {
            tool.output = Some(agent.output(output));
        }
        if told["content"].is_array() {
            let mut told: Vec<_> = list(&told["content"]).filter_map(document).collect();
            if agent == Agent::OpenCode2 {
                // What it says beside the text is of no use to a person.
                tool.output = texts(&mut told).or(tool.output.take());
            }
            *documents = told;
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
            Some("pending" | "in_progress") => ToolStatus::Running,
            _ => tool.status,
        };
        let starts = tool.native_agents.is_some() || antigravity::starts_agents(told);
        let starts = starts && agent == Agent::Antigravity && told["_meta"]["is_mcp_tool_call"] != true;
        tool.native_agents = starts.then(|| vec![antigravity::started(tool)]);
    }

    /// What it looks like now. While it runs, its text is an output that grows.
    fn show(&self) -> Tool {
        let mut tool = Tool { documents: self.documents.clone(), ..self.tool.clone() };
        if tool.output.is_none() && tool.status == ToolStatus::Running {
            tool.output = texts(&mut tool.documents);
        }
        tool.output = tool.output.map(head);
        for document in &mut tool.documents {
            if let Document::Markdown { text, .. } = document {
                *text = head(std::mem::take(text));
            }
        }
        tool
    }
}

/// Takes the untitled texts out of these documents.
fn texts(documents: &mut Vec<Document>) -> Option<String> {
    let mut texts = vec![];
    documents.retain(|document| match document {
        Document::Markdown { text, title: None } => {
            texts.push(text.clone());
            false
        }
        Document::Markdown { .. } | Document::Diff { .. } | Document::Image { .. } => true,
    });
    (!texts.is_empty()).then(|| texts.join("\n"))
}

fn head(text: String) -> String {
    match text.char_indices().nth(LONGEST).filter(|_| text.len() > LONGEST) {
        Some((at, _)) => format!("{}\n[cut at {LONGEST} characters]", &text[..at]),
        None => text,
    }
}

/// What the output has more than before, when nothing else changed.
fn more<'a>(before: &Tool, after: &'a Tool) -> Option<&'a str> {
    let same = Tool { output: after.output.clone(), ..before.clone() } == *after;
    let (before, after) = (before.output.as_deref(), after.output.as_deref());
    after.unwrap_or_default().strip_prefix(before.unwrap_or_default()).filter(|_| same)
}

fn document(told: &Value) -> Option<Document> {
    let field = |name: &str| text(&told[name]);
    let says = |title, text| Document::Markdown { title, text };
    Some(match told["type"].as_str()? {
        "content" => return document(&told["content"]),
        "text" => says(None, field("text")),
        "image" if words(&told["data"]).len() > LARGEST_IMAGE => {
            let size = words(&told["data"]).len() as f64 / 1_048_576.0;
            let text = format!("The image is too large to show: {size:.1} MB of base64, over the 2.0 MB cap.");
            says(None, text)
        }
        "image" => Document::Image { mime_type: field("mimeType"), data: field("data"), alt: None },
        "diff" => {
            let (path, old_text, new_text) = (field("path"), field("oldText"), field("newText"));
            let size = old_text.chars().count() + new_text.chars().count();
            // Half a change would read as a real one.
            if size > LONGEST {
                says(Some(path), format!("The change is too large to show here ({size} characters)."))
            } else {
                Document::Diff { path, old_text, new_text }
            }
        }
        _ => return None,
    })
}

impl Acp {
    pub(super) fn permission(&mut self, id: Value, params: &Value, out: &mut Out) {
        let (told, options) = (&params["toolCall"], &params["options"]);
        let (name, title) = (text(&told["toolCallId"]), string(&told["title"]));
        let question = self.agent == Agent::Antigravity && antigravity::is_question(&name, options);
        // A subagent of OpenCode asks as well when no prompt runs.
        let is_allowed = self.agent == Agent::OpenCode2 && self.session.permission_mode == PermissionMode::Yolo;
        if self.state != State::Answering {
            let option = if is_allowed { pick(options, ["allow_once", "allow_always"]) } else { Value::Null };
            return decide(&id, option, out);
        }
        self.release(out);
        // The calls of a subagent are not told of here: nothing would say that this one is over.
        let is_own = params["sessionId"].as_str() == self.session.resume.as_deref();
        let call = if is_own { name.clone() } else { String::new() };
        if self.session.permission_mode == PermissionMode::Yolo && !question {
            let option = pick(options, ["allow_once", "allow_always"]);
            self.permits(&call, &option);
            return decide(&id, option, out);
        }
        let about = if question {
            let option =
                |it: &Value| QuestionOption { id: text(&it["optionId"]), label: text(&it["name"]), description: None };
            let (options, text) = (list(options).map(option).collect(), title.unwrap_or("Antigravity asks".into()));
            // It takes one of its options and no word, so nothing can tell its model that the answer comes later.
            About::Question { text, options, allow_text: false, multiple: false, waits: true }
        } else {
            let tool = string(&told["name"]).or(title.clone()).unwrap_or_else(|| name.clone());
            About::Permission { tool, input: told["rawInput"].clone(), description: title, path: None }
        };
        let ask = id.to_string();
        self.asks.insert(ask.clone(), Asking { id, options: options.clone(), call, is_question: false });
        out.event(Event::Ask(Box::new(Ask { id: ask, about })));
    }

    /// The [bridge](crate::opencode) of OpenCode 2 asks for a field of a form. The protocol has no word for it.
    pub(super) fn question(&mut self, id: Value, params: &Value, out: &mut Out) {
        if self.state != State::Answering {
            return answer(out, &id, Value::Null);
        }
        self.release(out);
        let option = |it: &Value| QuestionOption { id: text(&it["id"]), label: text(&it["label"]), description: None };
        let about = About::Question {
            text: text(&params["text"]),
            options: list(&params["options"]).map(option).collect(),
            allow_text: params["allowText"] == true,
            multiple: params["multiple"] == true,
            // The bridge of an older Boite, which outlives the update, says nothing of it and waits.
            waits: params["waits"] != false,
        };
        let ask = id.to_string();
        self.asks.insert(ask.clone(), Asking { id, options: Value::Null, call: String::new(), is_question: true });
        out.event(Event::Ask(Box::new(Ask { id: ask, about })));
    }

    /// Somebody else answered, or nobody has to any more.
    pub(super) fn withdraw(&mut self, id: &Value, out: &mut Out) {
        if let Some(asking) = self.asks.remove(&id.to_string()) {
            decide(&asking.id, Value::Null, out);
            out.event(Event::Withdraw(id.to_string()));
        }
    }

    pub(super) fn reply(&mut self, ask: &str, reply: Reply, out: &mut Out) {
        let Some(Asking { id, options, call, is_question }) = self.asks.remove(ask) else { return };
        if is_question {
            let told = match reply {
                // The bridge knows whether a model reads it, or a program that takes it as it is.
                Reply::Answered(told) => {
                    let note = (told.by_script == Some(true)).then_some(BY_SCRIPT);
                    json!({ "optionIds": told.option_ids, "text": told.text, "note": note })
                }
                Reply::Later => json!({ "optionIds": [], "text": LATER }),
                Reply::Allow { .. } | Reply::Deny | Reply::Skipped => Value::Null,
            };
            return answer(out, &id, told);
        }
        let option = match reply {
            Reply::Allow { always: false } => pick(&options, ["allow_once", "allow_always"]),
            Reply::Allow { always: true } => pick(&options, ["allow_always", "allow_once"]),
            Reply::Deny => return decide(&id, pick(&options, ["reject_once", "reject_always"]), out),
            Reply::Answered(answer) => {
                let chosen = json!(answer.option_ids.first());
                let is_one = list(&options).any(|option| option["optionId"] == chosen);
                return decide(&id, if is_one { chosen } else { Value::Null }, out);
            }
            Reply::Skipped | Reply::Later => return decide(&id, Value::Null, out),
        };
        self.permits(&call, &option);
        decide(&id, option, out);
    }

    /// An agent may run what it was allowed before it says that it does.
    fn permits(&mut self, call: &str, option: &Value) {
        if !option.is_null() && !call.is_empty() && !self.cards.knows(call) {
            self.permitted.insert(call.into());
        }
    }
}

/// A permission that waits for the person.
#[derive(Debug, Serialize, Deserialize)]
pub struct Asking {
    pub id: Value,
    options: Value,
    call: String,
    /// It is answered in words of the person, and not with one of its options.
    #[serde(default)]
    is_question: bool,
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
