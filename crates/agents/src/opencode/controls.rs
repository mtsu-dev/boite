//! The models, the efforts and the modes of OpenCode, as the options of a conversation of the protocol.

use crate::read::{list, text, words};
use serde_json::{Value, json};

#[derive(Debug, Default)]
pub struct Controls {
    models: Vec<Value>,
    agents: Vec<Value>,
    commands: Vec<Value>,
    /// `providerID`, `id`, and `variant` when an effort was chosen.
    model: Value,
    mode: String,
}

/// What changes once the server agreed.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Model(Value),
    Mode(String),
}

impl Change {
    /// Where to ask for it, under the conversation, and with what.
    pub fn request(&self) -> (&'static str, Value) {
        match self {
            Self::Model(model) => ("model", json!({ "model": model })),
            Self::Mode(mode) => ("agent", json!({ "agent": mode })),
        }
    }
}

/// The agents a person can talk to.
pub fn primary(told: &Value) -> Vec<Value> {
    list(told).filter(|agent| agent["mode"] != "subagent" && agent["hidden"] != true).cloned().collect()
}

fn named(model: &Value) -> String {
    format!("{}/{}", words(&model["providerID"]), words(&model["id"]))
}

impl Controls {
    /// `preferred` is the model of a conversation that names none.
    pub fn new(session: &Value, models: &Value, preferred: &Value, agents: Vec<Value>, commands: &Value) -> Self {
        let chosen = if session["model"].is_object() { &session["model"] } else { preferred };
        let mut model = json!({ "providerID": chosen["providerID"], "id": chosen["id"] });
        if let Some(variant) = chosen["variant"].as_str().filter(|variant| !variant.is_empty()) {
            model["variant"] = json!(variant);
        }
        let first = || agents.first().map(|agent| text(&agent["id"]));
        let named = [session["agent"].as_str().map(String::from), first()].into_iter().flatten();
        let mode = named.into_iter().find(|mode| !mode.is_empty()).unwrap_or_else(|| "build".into());
        let models = list(models).filter(|model| model["enabled"] != false).cloned().collect();
        Self { models, commands: list(commands).cloned().collect(), model, mode, agents }
    }

    pub fn options(&self) -> Value {
        let choice = |value: &str, name: &Value| json!({ "value": value, "name": name.as_str().unwrap_or(value) });
        let models = self.models.iter().map(|model| {
            let name = if words(&model["name"]).is_empty() { &model["id"] } else { &model["name"] };
            choice(&named(model), name)
        });
        let variants = list(&self.known()["variants"]).map(|variant| choice(words(&variant["id"]), &variant["id"]));
        let levels = [json!({ "value": "default", "name": "Default" })].into_iter().chain(variants);
        let modes = self.agents.iter().map(|agent| choice(words(&agent["id"]), &agent["name"]));
        let select = |id: &str, name: &str, now: &str, options: Vec<Value>| json!({ "id": id, "category": id, "name": name, "type": "select", "currentValue": now, "options": options });
        json!([
            select("model", "Model", &named(&self.model), models.collect()),
            select("thought_level", "Thinking", self.model["variant"].as_str().unwrap_or("default"), levels.collect()),
            select("mode", "Mode", &self.mode, modes.collect()),
        ])
    }

    pub fn change(&self, option: &str, value: &str) -> Result<Change, String> {
        match option {
            "mode" => Ok(Change::Mode(value.into())),
            "model" => match value.split_once('/').filter(|(provider, id)| !provider.is_empty() && !id.is_empty()) {
                Some((provider, id)) => Ok(Change::Model(json!({ "providerID": provider, "id": id }))),
                None => Err(format!("OpenCode model must be provider/model, received {value}")),
            },
            "thought_level" => {
                let mut model = json!({ "providerID": self.model["providerID"], "id": self.model["id"] });
                if value != "default" {
                    model["variant"] = json!(value);
                }
                Ok(Change::Model(model))
            }
            _ => Err(format!("OpenCode configId must be model, thought_level or mode, received {option}")),
        }
    }

    pub fn changed(&mut self, change: Change) {
        match change {
            Change::Model(model) => self.model = model,
            Change::Mode(mode) => self.mode = mode,
        }
    }

    pub fn has_command(&self, name: &str) -> bool {
        self.commands.iter().any(|command| command["name"] == name)
    }

    pub fn commands(&self) -> Value {
        let compact = json!({ "name": "compact", "description": "Compact the session" });
        let own = self.commands.iter();
        let own = own.map(|told| json!({ "name": told["name"], "description": text(&told["description"]) }));
        [compact].into_iter().chain(own).collect()
    }

    /// How many tokens the model reads at most, 0 when nobody knows.
    pub fn window(&self) -> u64 {
        self.known()["limit"]["context"].as_u64().unwrap_or_default()
    }

    /// What OpenCode measures against when it decides to sum up: what a request may hold, when that is less.
    pub fn ceiling(&self) -> Option<u64> {
        let limit = &self.known()["limit"];
        let sizes = [&limit["input"], &limit["context"]].into_iter().filter_map(Value::as_u64);
        sizes.filter(|size| *size > 0).min()
    }

    fn known(&self) -> &Value {
        let is_it = |model: &&Value| model["providerID"] == self.model["providerID"] && model["id"] == self.model["id"];
        self.models.iter().find(is_it).unwrap_or(&Value::Null)
    }
}
