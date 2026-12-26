//! What was said with an agent outside Boite, read back from the file it keeps of a conversation.
//!
//! As in a codec, lines come in and nothing here opens a file: whoever does decides how much of it to read.

use crate::describe;
use api::messages::{Attachment, Kind, Part, Text, Tool, ToolStatus};
use serde_json::Value;

/// Reads the lines of one file, from the first.
pub trait Reader: Send {
    fn line(&mut self, line: &Value, past: &mut Past);
}

/// A conversation, as far as its file was read.
#[derive(Debug, Default)]
pub struct Past {
    /// Its name, when the file says it.
    pub id: Option<String>,
    /// The folder it began in.
    pub cwd: Option<String>,
    /// What the agent calls it.
    pub title: Option<String>,
    /// The last one that answered.
    pub model: Option<String>,
    /// Another agent began it.
    pub is_subagent: bool,
    /// The one whose agent began it, when the file says it.
    pub parent: Option<String>,
    pub exchanges: Vec<Exchange>,
}

/// A prompt and what came of it. The moments are as the file has them: ISO 8601, in UTC.
#[derive(Debug, Default)]
pub struct Exchange {
    pub prompt: String,
    /// It is for the program of the agent, such as `/model`.
    pub is_command: bool,
    pub images: Vec<Attachment>,
    pub parts: Vec<Part>,
    pub asked_at: String,
    /// When the answer began, if one did.
    pub answered_at: Option<String>,
    pub ended_at: String,
}

impl Past {
    /// The prompt that says what the conversation is about. There is none when all it has is commands to the program
    /// that no agent answered.
    pub fn subject(&self) -> Option<&str> {
        let is_answered = |exchange: &&Exchange| exchange.parts.iter().any(|part| !matches!(part, Part::Error { .. }));
        let first = self.exchanges.first().filter(|_| self.exchanges.iter().any(|exchange| is_answered(&exchange)));
        self.asked().or(first).map(|exchange| &*exchange.prompt)
    }

    /// The first exchange that is no command.
    pub fn asked(&self) -> Option<&Exchange> {
        self.exchanges.iter().find(|exchange| !exchange.is_command)
    }

    /// Nothing more comes.
    pub fn close(&mut self) {
        for part in self.exchanges.iter_mut().flat_map(|exchange| &mut exchange.parts) {
            if let Part::Tool(tool) = part {
                if tool.status == ToolStatus::Running {
                    tool.status = ToolStatus::Error;
                    tool.output = Some("no result in the transcript".into());
                }
                describe(tool);
            }
        }
    }

    /// More of the answer. A text goes on with the one before it after `between`, or begins another part without it.
    pub(crate) fn add(&mut self, part: Part, between: Option<&str>, at: &str) {
        let Some(exchange) = self.exchanges.last_mut() else { return };
        match (exchange.parts.last_mut(), part, between) {
            (Some(Part::Text(before)), Part::Text(Text { text, .. }), Some(between)) => {
                before.text += between;
                before.text += &text;
            }
            (_, part, _) => exchange.parts.push(part),
        }
        exchange.answered_at.get_or_insert_with(|| at.into());
        exchange.ends(at);
    }

    /// The call that waits for its result.
    pub(crate) fn call(&mut self, id: &str, at: &str) -> Option<&mut Tool> {
        self.exchanges.last_mut()?.ends(at);
        let parts = self.exchanges.iter_mut().rev().flat_map(|exchange| exchange.parts.iter_mut().rev());
        let mut calls = parts.filter_map(|part| if let Part::Tool(tool) = part { Some(tool) } else { None });
        calls.find(|tool| tool.tool_id == id && tool.status == ToolStatus::Running)
    }
}

impl Exchange {
    fn ends(&mut self, at: &str) {
        if at > &*self.ended_at {
            self.ended_at = at.into();
        }
    }
}

pub(crate) fn image(mime_type: &str, data: &str) -> Attachment {
    Attachment { kind: Kind::Image, mime_type: mime_type.into(), data: data.into(), name: None }
}
