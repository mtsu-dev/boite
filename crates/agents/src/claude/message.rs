//! The answer of the model, one request after the other.
//!
//! It comes twice: in pieces as the model writes it (`stream_event`), then whole, a block at a time (`assistant`). The
//! pieces are what is shown, and the whole gives the input of the calls. A gateway may send the whole alone.

use super::{Claude, failure::Refused, stream::caches};
use crate::{
    Event, Out,
    read::{list, string, words},
};
use api::messages::{Document, Tool, ToolStatus};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The name of the model for what the program answers itself, as to `/cost`.
const NOBODY: &str = "<synthetic>";

/// The answer to one request, as it comes.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Message {
    id: String,
    model: String,
    /// It comes in pieces, and none says yet how it ends.
    is_open: bool,
    /// What comes without a name is of this one, until the results of its calls came.
    takes_unnamed: bool,
    /// How full the window was is known from it.
    is_measured: bool,
    /// The calls it writes, by the index of their block.
    calls: BTreeMap<u64, String>,
    /// What came of its text and of its thoughts in pieces.
    text: String,
    thoughts: String,
    /// Whether each of its last two blocks is a thought that says something.
    thinks: [bool; 2],
}

impl Message {
    /// Whether a whole block belongs to this one. Some gateways name neither.
    fn has(&self, id: &str, block: &Value) -> bool {
        let is_named = !id.is_empty() && !self.id.is_empty();
        let is_call = self.calls.values().any(|call| block["id"] == call.as_str());
        is_call || if is_named { self.id == id } else { self.takes_unnamed }
    }

    fn next_block(&mut self, says: bool) {
        self.thinks = [self.thinks[1], says];
    }

    /// From 5.1 on, a model writes what it says to the person before a call as a thought of its own. Older ones write
    /// it as text.
    fn speaks_in_thoughts(&self) -> bool {
        let Some((_, name)) = self.model.split_once("claude-") else { return false };
        let mut fields = name.split('-').skip(1).map(|field| field.parse::<u32>().ok());
        let (major, minor) = (fields.next().flatten(), fields.next().flatten().filter(|minor| *minor < 100));
        major.is_some_and(|major| (major, minor.unwrap_or(0)) >= (5, 1))
    }
}

impl Claude {
    pub(super) fn piece(&mut self, event: &Value, out: &mut Out) {
        let (index, delta) = (event["index"].as_u64().unwrap_or_default(), &event["delta"]);
        match words(&event["type"]) {
            "message_start" => {
                self.begin(&event["message"], out);
                self.message.is_open = true;
                self.measure(&event["message"]["usage"], out);
            }
            "content_block_start" => {
                let block = &event["content_block"];
                match words(&block["type"]) {
                    "tool_use" => {
                        self.before_a_call(out);
                        let tool_id = words(&block["id"]).to_string();
                        self.message.calls.insert(index, tool_id.clone());
                        let (name, input) = (words(&block["name"]).into(), block["input"].clone());
                        self.call(
                            Tool { tool_id, name, input, input_text: Some(Some(String::new())), ..Tool::default() },
                            out,
                        );
                    }
                    "thinking" => self.new_thought(out),
                    _ => self.message.next_block(false),
                }
            }
            "content_block_delta" => match words(&delta["type"]) {
                "text_delta" => {
                    self.message.text += words(&delta["text"]);
                    out.event(Event::Text(words(&delta["text"]).into()));
                }
                "thinking_delta" => self.thinks(words(&delta["thinking"]), out),
                "input_json_delta" => {
                    if let Some(tool_id) = self.message.calls.get(&index).cloned() {
                        out.event(Event::Input { tool_id, text: words(&delta["partial_json"]).into() });
                    }
                }
                _ => {}
            },
            "message_delta" => {
                // It counts all the passes of a request that a server ran tools for. The last one is what the window holds.
                if event["usage"]["iterations"].is_array() {
                    self.measure(&event["usage"], out);
                }
                if let Some(turn) =
                    self.turn.as_mut().filter(|_| self.message.is_open && delta["stop_reason"] == "refusal")
                {
                    turn.declined.push(self.message.id.clone());
                }
                self.message.is_open &= delta["stop_reason"].is_null();
            }
            _ => {}
        }
    }

    /// The model answers a request.
    fn begin(&mut self, message: &Value, out: &mut Out) {
        let (id, model) = (words(&message["id"]).to_string(), words(&message["model"]));
        // It answers with another one when the one asked for is down, or refuses.
        let is_other = self.model.as_deref().is_some_and(|known| known != model);
        if is_other && !model.is_empty() && model != NOBODY {
            self.model = Some(model.into());
            out.event(Event::Model(model.into()));
        }
        self.message = Message { id: id.clone(), model: model.into(), takes_unnamed: true, ..Message::default() };
        self.is_cut = false;
        out.event(Event::Request(id));
    }

    /// How full the window was for a request, if the program counted it.
    fn measure(&mut self, usage: &Value, out: &mut Out) {
        let last = list(&usage["iterations"]).rfind(|pass| pass["type"] == "message").unwrap_or(usage);
        let read = ["cache_read_input_tokens", "cache_creation_input_tokens"].map(|field| last[field].as_u64());
        if let Some(input) = last["input_tokens"].as_u64() {
            self.message.is_measured = true;
            self.fills(input + read.into_iter().flatten().sum::<u64>(), out);
            caches(usage, out);
        }
    }

    fn new_thought(&mut self, out: &mut Out) {
        if self.message.speaks_in_thoughts() {
            out.event(Event::Apart);
        }
        self.message.next_block(false);
    }

    fn thinks(&mut self, text: &str, out: &mut Out) {
        self.message.thoughts += text;
        self.message.thinks[1] |= !text.trim().is_empty();
        out.event(Event::Thinking(text.into()));
    }

    /// Two thoughts before a call are what the model thought and what it tells the person. One alone is a thought.
    fn before_a_call(&mut self, out: &mut Out) {
        if self.message.thinks == [true, true] && self.message.speaks_in_thoughts() {
            out.event(Event::Aloud);
        }
        self.message.next_block(false);
    }

    pub(super) fn whole(&mut self, line: &Value, out: &mut Out) {
        if let Some(refused) = Refused::of(line) {
            // The turn ends with the result, which tells an account that is signed out from one that may not do this.
            if let Some(turn) = &mut self.turn {
                turn.refused = Some(refused);
            }
            return;
        }
        let message = &line["message"];
        for block in list(&message["content"]) {
            if !self.message.has(words(&message["id"]), block) {
                self.begin(message, out);
            }
            if !self.message.is_measured {
                self.measure(&message["usage"], out);
            }
            match words(&block["type"]) {
                "text" => {
                    let text = words(&block["text"]);
                    if !text.is_empty() && !self.message.text.contains(text) {
                        self.message.next_block(false);
                        out.event(Event::Text(text.into()));
                    }
                }
                "thinking" => {
                    let thought = words(&block["thinking"]);
                    if !thought.is_empty() && !self.message.thoughts.contains(thought) {
                        self.new_thought(out);
                        self.thinks(thought, out);
                    }
                }
                "tool_use" => {
                    let (tool_id, name) = (words(&block["id"]).to_string(), words(&block["name"]).to_string());
                    if !self.message.calls.values().any(|call| *call == tool_id) {
                        self.before_a_call(out);
                    }
                    let input = block["input"].clone();
                    let documents = diffs(&name, &input);
                    self.call(Tool { tool_id, name, input, documents, ..Tool::default() }, out);
                }
                _ => {}
            }
        }
    }

    fn call(&mut self, tool: Tool, out: &mut Out) {
        if let Some(turn) = &mut self.turn {
            turn.calls.insert(tool.tool_id.clone(), tool.clone());
            out.event(Event::Tool(Box::new(tool)));
        }
    }

    pub(super) fn results(&mut self, line: &Value, out: &mut Out) {
        let Some(turn) = &mut self.turn else { return };
        self.message.takes_unnamed &= self.message.is_open;
        for block in list(&line["message"]["content"]) {
            let Some(mut tool) = turn.calls.remove(words(&block["tool_use_id"])) else { continue };
            tool.status = if block["is_error"] == true { ToolStatus::Error } else { ToolStatus::Done };
            tool.output = Some(output(&block["content"], &mut tool.documents));
            if tool.name == "ScheduleWakeup" && tool.status == ToolStatus::Done {
                self.wakes.extend(string(&tool.input["prompt"]));
            }
            out.event(Event::Tool(Box::new(tool)));
        }
    }

    /// The connection was cut in the middle of an answer, which comes again from its beginning.
    pub(super) fn again(&mut self, out: &mut Out) {
        if self.message.is_open {
            self.message.is_open = false;
            out.event(Event::TakeBack(self.message.id.clone()));
        }
    }
}

/// What an edit changes, readable before it is done.
pub(super) fn diffs(name: &str, input: &Value) -> Vec<Document> {
    let Some(path) = string(&input["file_path"]).filter(|path| !path.is_empty()) else { return vec![] };
    let diff = |old: Option<&str>, new: &Value| {
        Some(Document::Diff { path: path.clone(), old_text: old?.into(), new_text: new.as_str()?.into() })
    };
    let edit = |edit: &Value| diff(edit["old_string"].as_str(), &edit["new_string"]);
    match name {
        "Edit" => edit(input).into_iter().collect(),
        "Write" => diff(Some(""), &input["content"]).into_iter().collect(),
        "MultiEdit" => list(&input["edits"]).filter_map(edit).collect(),
        _ => vec![],
    }
}

/// The text of a result. Its images go to `documents`.
pub(super) fn output(content: &Value, documents: &mut Vec<Document>) -> String {
    let Some(blocks) = content.as_array() else { return words(content).into() };
    let mut said = vec![];
    for block in blocks {
        let source = &block["source"];
        match words(&block["type"]) {
            "text" => said.push(words(&block["text"]).to_string()),
            "image" if source["type"] == "base64" => {
                let (mime_type, data) = (words(&source["media_type"]).into(), words(&source["data"]).into());
                documents.push(Document::Image { mime_type, data, alt: None });
            }
            _ => said.push(block.to_string()),
        }
    }
    said.join("\n")
}
