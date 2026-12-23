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

/// A step of the agent's own to-do list, by its place in it. `field` is what holds its words.
pub fn task((index, step): (usize, &Value), field: &str) -> Task {
    let status = match words(&step["status"]) {
        "completed" => TaskStatus::Completed,
        "inProgress" | "in_progress" => TaskStatus::InProgress,
        _ => TaskStatus::Pending,
    };
    Task { id: index.to_string(), text: text(&step[field]), status }
}
