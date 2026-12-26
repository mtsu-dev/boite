//! What a server says, without the keys it was given. Most is [masked](crate::secrets::mask) wherever it shows; here even
//! a short key is, and one that is written in another way.

use super::safe::Own;
use crate::{App, order, secrets::mask::REDACTED};
use serde_json::{Map, Value};
use std::mem::take;

/// The shortest key that is covered. A shorter one is in too many words.
const SHORTEST: usize = 4;
/// Names of the protocol, which no key changes.
const NAMES: [&str; 58] = [
    "$schema",
    "additionalProperties",
    "annotations",
    "arguments",
    "blob",
    "capabilities",
    "code",
    "completions",
    "content",
    "data",
    "default",
    "description",
    "enum",
    "error",
    "experimental",
    "id",
    "inputSchema",
    "instructions",
    "isError",
    "items",
    "jsonrpc",
    "latencyMs",
    "listChanged",
    "logging",
    "message",
    "method",
    "mimeType",
    "name",
    "nextCursor",
    "ok",
    "outputSchema",
    "params",
    "prompts",
    "properties",
    "protocolVersion",
    "readOnly",
    "readOnlyHint",
    "required",
    "resource",
    "resourceTemplates",
    "resources",
    "result",
    "serverInfo",
    "serverName",
    "structuredContent",
    "subscribe",
    "text",
    "title",
    "tools",
    "type",
    "uri",
    "uriTemplate",
    "version",
    "_meta",
    "progress",
    "progressToken",
    "requestId",
    "total",
];

#[derive(Clone)]
pub struct Cover {
    app: &'static App,
    /// The keys that are too short for the mask of everything.
    short: Vec<String>,
}

impl Cover {
    pub fn new(app: &'static App, own: &Own) -> Self {
        let values = own.env.values().chain(own.headers.values());
        let bare = |value: &String| {
            let value = value.trim();
            [Some(value.to_string()), value.split_once(' ').map(|(_, bare)| bare.trim().to_string())]
        };
        let short = values.flat_map(bare).flatten().filter(|value| value.len() >= SHORTEST);
        let mut short: Vec<_> = short.filter(|value| value.len() < crate::secrets::mask::SHORTEST).collect();
        order::by_key(&mut short, |value| std::cmp::Reverse(value.len()));
        Self { app, short }
    }

    pub fn text(&self, text: &str) -> String {
        let text = self.app.secrets.known.over(text).into_owned();
        self.short.iter().fold(text, |text, key| text.replace(key, REDACTED))
    }

    /// What JSON says is covered as it reads, for a value may be written in more than one way.
    pub fn wire(&self, text: &str) -> String {
        let Ok(mut message) = api::json::read::<Value>(text) else { return self.text(text) };
        if self.message(&mut message) { message.to_string() } else { text.into() }
    }

    /// Covers a message, and tells whether there was anything to cover. What it is for stays readable.
    pub fn message(&self, message: &mut Value) -> bool {
        let Value::Object(fields) = message else { return self.value(message) };
        let said = fields.iter_mut().filter(|(name, _)| !["jsonrpc", "id", "method"].contains(&name.as_str()));
        let found = said.fold(false, |found, (_, value)| self.value(value) | found);
        self.names(fields) | found
    }

    pub fn value(&self, value: &mut Value) -> bool {
        match value {
            Value::String(text) => {
                let covered = self.text(text);
                let found = covered != *text;
                *text = covered;
                found
            }
            Value::Array(items) => items.iter_mut().fold(false, |found, item| self.value(item) | found),
            Value::Object(fields) => {
                let found = fields.values_mut().fold(false, |found, value| self.value(value) | found);
                self.names(fields) | found
            }
            _ => false,
        }
    }

    fn names(&self, fields: &mut Map<String, Value>) -> bool {
        let is_open = |name: &String| !NAMES.contains(&name.as_str()) && self.text(name) != *name;
        let found = fields.keys().any(is_open);
        if found {
            let named = |(name, value)| (if is_open(&name) { self.text(&name) } else { name }, value);
            *fields = take(fields).into_iter().map(named).collect();
        }
        found
    }
}
