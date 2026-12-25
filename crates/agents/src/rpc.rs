//! JSON-RPC 2.0, one message a line, as Codex, Muse and every ACP agent speak it.
//!
//! A codec waits for several answers at once, and another process may be the one that receives them. What an answer
//! is for is therefore a value of the codec, `T`, that is saved with the rest of it.

use crate::Out;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The requests of one conversation with an agent.
#[derive(Debug, Serialize, Deserialize)]
pub struct Rpc<T> {
    sent: u64,
    waiting: BTreeMap<u64, T>,
}

/// What the agent sent.
#[derive(Debug, PartialEq)]
pub enum Message<T> {
    /// It says something.
    Notice { method: String, params: Value },
    /// It asks something, and waits for [`answer`] or [`refuse`].
    Request { id: Value, method: String, params: Value },
    /// It answers what was [asked](Rpc::ask).
    Answer { to: T, result: Result<Value, Fault> },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Fault {
    pub code: i64,
    pub message: String,
    #[serde(default)]
    pub data: Value,
}

impl<T> Default for Rpc<T> {
    fn default() -> Self {
        Self::after(0)
    }
}

impl<T> Rpc<T> {
    /// Goes on where so many requests were sent already.
    pub fn after(sent: u64) -> Self {
        Self { sent, waiting: BTreeMap::new() }
    }

    /// Sends a request, and gives its number. Its answer comes back with `to`.
    pub fn ask(&mut self, out: &mut Out, method: &str, params: impl Serialize, to: T) -> u64 {
        self.sent += 1;
        self.waiting.insert(self.sent, to);
        out.send(&json!({ "jsonrpc": "2.0", "id": self.sent, "method": method, "params": params }));
        self.sent
    }

    /// What it has yet to answer, the oldest first.
    pub fn unanswered(&self) -> impl Iterator<Item = &T> {
        self.waiting.values()
    }

    /// Reads a line, or `None` when it is no message or answers nothing that was asked. Codex leaves out `jsonrpc`.
    pub fn read(&mut self, line: &str) -> Option<Message<T>> {
        #[derive(Deserialize)]
        struct Line {
            id: Option<Value>,
            method: Option<String>,
            #[serde(default)]
            params: Value,
            #[serde(default)]
            result: Value,
            error: Option<Fault>,
        }
        let Line { id, method, params, result, error } = api::json::read(line).ok()?;
        Some(match (method, id) {
            (Some(method), Some(id)) => Message::Request { id, method, params },
            (Some(method), None) => Message::Notice { method, params },
            (None, id) => {
                Message::Answer { to: self.waiting.remove(&id?.as_u64()?)?, result: error.map_or(Ok(result), Err) }
            }
        })
    }
}

/// Says something that needs no answer.
pub fn notify(out: &mut Out, method: &str, params: impl Serialize) {
    out.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
}

/// Answers a request of the agent.
pub fn answer(out: &mut Out, id: &Value, result: impl Serialize) {
    out.send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

pub fn refuse(out: &mut Out, id: &Value, code: i32, message: &str) {
    out.send(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_finds_what_it_was_for_even_in_another_process() {
        let mut out = Out::default();
        let mut rpc = Rpc::default();
        rpc.ask(&mut out, "first", json!({}), "one".to_string());
        rpc.ask(&mut out, "second", json!({ "a": 1 }), "two".to_string());
        let last: Value = serde_json::from_str(out.stdin.lines().last().unwrap()).unwrap();
        assert_eq!(last, json!({ "jsonrpc": "2.0", "id": 2, "method": "second", "params": { "a": 1 } }));
        let mut rpc: Rpc<String> = serde_json::from_value(json!(rpc)).unwrap();
        let fault = Fault { code: -1, message: "no".into(), data: Value::Null };
        assert_eq!(
            rpc.read(r#"{"id":2,"error":{"code":-1,"message":"no"}}"#),
            Some(Message::Answer { to: "two".into(), result: Err(fault) }),
        );
        assert_eq!(
            rpc.read(r#"{"id":1,"result":3}"#),
            Some(Message::Answer { to: "one".into(), result: Ok(json!(3)) })
        );
        assert_eq!(rpc.read(r#"{"id":1,"result":3}"#), None);
        assert_eq!(rpc.read("npm warn"), None);
        let half = Message::Notice { method: "said".into(), params: json!("cut \u{FFFD}") };
        assert_eq!(
            rpc.read(r#"{"method":"said","params":"cut \ud83d"}"#),
            Some(half),
            "JavaScript cuts a character in two"
        );
        let request = Message::Request { id: json!("x"), method: "may".into(), params: Value::Null };
        assert_eq!(rpc.read(r#"{"id":"x","method":"may"}"#), Some(request));
    }
}
