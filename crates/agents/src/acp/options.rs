//! The model, the effort and the permission mode of a conversation.
//!
//! An agent lists what it lets a client choose, either as `configOptions` that all change the same way, or as `modes`
//! and `models` with a method of their own.

use super::Agent;
use crate::{
    Session,
    read::{list, string, text},
};
use api::{
    providers::{self, Efforts, Model},
    threads::PermissionMode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Control {
    Model,
    Effort,
    Mode,
}

/// The models an agent lets a client choose. Grok alone wants them changed another way than by its option for them.
pub fn models(told: &Value, agent: Agent) -> Vec<Model> {
    let option = list(&told["configOptions"]).find(|option| option["category"] == "model" && agent != Agent::Grok);
    let (listed, current) = match option {
        Some(option) => (list(&option["options"]).flat_map(group).collect(), &option["currentValue"]),
        None => (list(&told["models"]["availableModels"]).collect::<Vec<_>>(), &told["models"]["currentModelId"]),
    };
    let model = |entry: &Value| {
        let id = entry["modelId"].as_str().or(entry["value"].as_str())?;
        let name = entry["name"].as_str().unwrap_or(id).into();
        let effort = efforts(&entry["_meta"]);
        Some(Model { id: id.into(), name, default: *current == *id, effort, ..Model::default() })
    };
    listed.into_iter().filter_map(model).collect()
}

/// The values of an option come by groups or not.
fn group(entry: &Value) -> Vec<&Value> {
    if entry["options"].is_array() { list(&entry["options"]).collect() } else { vec![entry] }
}

/// The scale Grok gives with each model, from the most effort to the least.
fn efforts(meta: &Value) -> Option<Efforts> {
    let scale = || list(&meta["reasoningEfforts"]).filter(|level| level["id"].is_string());
    let level = |level: &Value| {
        let named = providers::Choice::named(level["id"].as_str().unwrap_or_default());
        let label = level["label"].as_str().map_or(named.label, Into::into);
        providers::Choice { id: named.id, label, description: string(&level["description"]) }
    };
    let levels: Vec<_> = scale().rev().map(level).collect();
    let marked = scale().find(|level| level["default"] == true).map(|level| text(&level["id"]));
    let current = meta["reasoningEffort"].as_str().filter(|id| levels.iter().any(|level| level.id == *id));
    let default = marked.or(current.map(Into::into)).or_else(|| Some(levels.last()?.id.clone()));
    (!levels.is_empty()).then_some(Efforts { levels, default })
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Options(BTreeMap<Control, Choice>);

#[derive(Debug, Default, Serialize, Deserialize)]
struct Choice {
    /// The config option that changes it. Without one, it has its own method.
    option: Option<String>,
    current: String,
    values: Vec<String>,
}

impl Options {
    pub fn read(&mut self, told: &Value) {
        let (model, modes) = (&told["models"]["currentModelId"], &told["modes"]);
        let known = list(&told["models"]["availableModels"]).find(|known| known["modelId"] == *model);
        let effort = known.map_or(&Value::Null, |known| &known["_meta"]);
        if told["configOptions"].is_array() {
            self.0.retain(|_, choice| choice.option.is_none());
        }
        let value = |entry: &Value| Some(entry["value"].as_str().or(entry["id"].as_str())?.into());
        let mut put = |control, option, current: &Value, values| {
            if let Some(current) = string(current) {
                let values = list(values).filter_map(value).collect();
                self.0.insert(control, Choice { option, current, values });
            }
        };
        // The models are not kept: there are hundreds, and the agent refuses the others.
        put(Control::Model, None, model, &Value::Null);
        put(Control::Effort, None, &effort["reasoningEffort"], &effort["reasoningEfforts"]);
        put(Control::Mode, None, &modes["currentModeId"], &modes["availableModes"]);
        // The first option of a kind counts.
        for told in list(&told["configOptions"]).rev() {
            let (id, current, values) = (Some(text(&told["id"])), &told["currentValue"], &told["options"]);
            match told["category"].as_str() {
                Some("model") => put(Control::Model, id, current, &Value::Null),
                Some("thought_level" | "thinking") => put(Control::Effort, id, current, values),
                Some("mode") => put(Control::Mode, id, current, values),
                _ => {}
            }
        }
        if let (Some(mode), Some(current)) = (self.0.get_mut(&Control::Mode), told["currentModeId"].as_str()) {
            mode.current = current.into();
        }
    }

    pub fn model(&self) -> Option<&str> {
        Some(&self.0.get(&Control::Model)?.current)
    }

    /// Whether the agent is in this very mode, rather than in one that stands in for it.
    pub fn keeps(&self, mode: PermissionMode) -> bool {
        let only_plans = |choice: &Choice| plain(&choice.current) == "plan";
        self.0.get(&Control::Mode).is_some_and(|choice| only_plans(choice) == (mode == PermissionMode::Plan))
    }

    /// The request that gives a control the value the session wants, unless it has it or has nothing like it.
    pub fn change(&self, control: Control, wanted: &Session) -> Option<(&'static str, Value, String)> {
        let choice = self.0.get(&control);
        let named = |name: &str| choice?.values.iter().find(|value| plain(value) == plain(name));
        let value = match control {
            Control::Model => wanted.asked_model()?,
            Control::Effort => named(wanted.effort.as_deref().unwrap_or("default"))?,
            Control::Mode => modes(wanted.permission_mode).find_map(named)?,
        };
        if choice.is_some_and(|choice| choice.current == *value) {
            return None;
        }
        let (method, params) = match (choice.and_then(|choice| choice.option.as_ref()), control) {
            (Some(option), _) => ("session/set_config_option", json!({ "configId": option, "value": value })),
            (None, Control::Mode) => ("session/set_mode", json!({ "modeId": value })),
            (None, Control::Model | Control::Effort) => {
                let model = wanted.asked_model().or(self.model());
                ("session/set_model", json!({ "modelId": model, "_meta": { "reasoningEffort": wanted.effort } }))
            }
        };
        Some((method, params, value.into()))
    }

    /// The agent took a value, and may say what became of the others.
    pub fn set(&mut self, control: Control, value: String, told: &Value) {
        self.0.entry(control).or_default().current = value;
        self.read(told);
    }
}

/// The names agents give a permission mode, the closest first. One that asks for more stands in for one they lack.
fn modes(mode: PermissionMode) -> impl Iterator<Item = &'static str> {
    let names = match mode {
        PermissionMode::Default => "",
        PermissionMode::AcceptEdits => "acceptEdits autoEdit",
        PermissionMode::BypassPermissions | PermissionMode::Yolo => "yolo bypassPermissions auto autoApprove",
        PermissionMode::Plan => "plan",
        PermissionMode::DontAsk => "dontAsk bypassPermissions yolo auto autoApprove",
    };
    names.split_whitespace().chain(["default", "build", "normal", "ask"])
}

/// `auto_edit`, `accept-edits` and `acceptEdits` are written one way.
fn plain(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}
