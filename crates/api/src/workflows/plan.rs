//! What an agent plans: the steps, what each waits for and what it promises to answer with.

use crate::{context::Asked, is_false, none, shared::Place};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// What a step promises to answer with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Shape {
    One(Kind),
    List(Box<[Shape; 1]>),
    /// An object with at least these keys.
    Object(BTreeMap<String, Shape>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    String,
    Number,
    Boolean,
    Any,
}

/// Something that holds or not of what steps answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    /// `step.field`, where a step that ran once per item is a list.
    pub path: String,
    #[serde(flatten)]
    pub test: Test,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Test {
    Equals(Value),
    NotEquals(Value),
    In(Vec<Value>),
    NotEmpty(bool),
    Empty(bool),
}

/// The steps from this one to the step that says so run again until the condition holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repeat {
    pub from: String,
    pub until: Condition,
    /// The first round included.
    pub max: u32,
}

/// A step, as it was planned.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    #[serde(default, skip_serializing_if = "none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub context: Option<Asked>,
    /// The machine of the group that it runs on, if that is another one.
    #[serde(default, skip_serializing_if = "none")]
    pub machine: Option<String>,
    /// The project it works in there, or where a mochi has it done when that is not in its own folder.
    #[serde(default, skip_serializing_if = "none")]
    pub project: Option<String>,
    /// What its agent is asked, with a hole for each `{{path}}`.
    pub task: String,
    /// The steps it waits for, beside those that it reads.
    #[serde(default, skip_serializing_if = "none")]
    pub after: Option<Vec<String>>,
    /// The path of a list: the step runs once per item.
    #[serde(default, skip_serializing_if = "none")]
    pub for_each: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub when: Option<Condition>,
    #[serde(default, skip_serializing_if = "none")]
    pub output: Option<Shape>,
    #[serde(default, skip_serializing_if = "none")]
    pub repeat: Option<Repeat>,
    /// What comes after it waits for the conversation.
    #[serde(default, skip_serializing_if = "is_false")]
    pub checkpoint: bool,
    /// The conversation reads its result at once, while what comes after it goes on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub milestone: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub worktree: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub compute: Option<Borrowed>,
}

/// The machine of somebody that a project [is shared](crate::shared) with, which does a step for this one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Borrowed {
    pub shared_project_id: String,
    pub host: Place,
    /// One that its owner lends.
    pub profile_id: String,
    pub base_commit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub name: String,
    pub steps: Vec<Step>,
    /// Those that it names.
    #[serde(default, skip_serializing_if = "none")]
    pub limits: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub max_concurrent: usize,
    pub max_steps: usize,
}
