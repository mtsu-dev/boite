//! Reads what an agent wrote. What is not there, or is of another kind, is empty: an agent of tomorrow may leave it out.

use api::threads::{Task, TaskStatus};
use serde_json::Value;

pub fn text(value: &Value) -> String {
    words(value).into()
}

/// The same, still in its place.
pub fn words(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The same, where no text is not an empty one.
pub fn string(value: &Value) -> Option<String> {
    value.as_str().map(String::from)
}

pub fn list(value: &Value) -> impl DoubleEndedIterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// Whether a gateway that shares several plans out says that none has anything left, whichever agent repeats it.
pub fn is_shared_out(said: &str, status: Option<u64>) -> bool {
    let said = said.to_lowercase().replace('\u{2019}', "'");
    // One that is down has no account either.
    let is_too_many = status == Some(429) || said.contains("429") || said.contains("too many requests");
    said.contains("no available subscription for this model")
        || said.contains("client's share is used up")
        || is_too_many && said.contains("all accounts for this provider are unavailable")
}

/// What an agent asks, after the word or two that it puts above it.
pub fn question(asked: &Value) -> String {
    let [head, body] = ["header", "question"].map(|name| words(&asked[name]).trim());
    match (head, body) {
        ("", only) | (only, "") => only.into(),
        (head, body) if head == body => body.into(),
        (head, body) => format!("{head}: {body}"),
    }
}

/// A step of the agent's own to-do list, by its place in it. `field` is what holds its words.
pub fn task((index, step): (usize, &Value), field: &str) -> Task {
    let status = match words(&step["status"]) {
        "completed" => TaskStatus::Completed,
        "inProgress" | "in_progress" => TaskStatus::InProgress,
        _ => TaskStatus::Pending,
    };
    Task { id: index.to_string(), text: text(&step[field]), status }
}
