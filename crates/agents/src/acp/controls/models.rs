//! The models of an agent as Boite lists them, each with the efforts it is known to take.

use super::{Agent, Controls, Kind, Row, string};
use crate::read::list;
use api::providers::{Choice, Efforts, Model};
use serde_json::Value;
use std::collections::BTreeSet;

/// From the least effort to the most. A scale with another name in it keeps the order of the agent.
const LEVELS: [&str; 10] = ["none", "off", "minimal", "extra-low", "low", "medium", "high", "xhigh", "max", "ultra"];

/// The value some agents list beside the levels: their own choice.
pub const OWN: &str = "default";

/// The models of an agent that has a method for them. Only Grok says what each takes.
pub fn listed(told: &Value, agent: Agent) -> Vec<Model> {
    let model = |entry: &Value| {
        let id = entry["modelId"].as_str().filter(|id| !id.is_empty())?;
        let name = entry["name"].as_str().filter(|name| !name.is_empty()).unwrap_or(id).into();
        let effort = (agent == Agent::Grok).then(|| efforts(&entry["_meta"])).flatten();
        Some(Model { id: id.into(), name, effort, ..Model::default() })
    };
    once(list(&told["models"]["availableModels"]).filter_map(model))
}

fn once(models: impl Iterator<Item = Model>) -> Vec<Model> {
    let mut known = BTreeSet::new();
    models.filter(|model| known.insert(model.id.clone())).collect()
}

/// The scale Grok gives with each model, from the most effort to the least.
fn efforts(meta: &Value) -> Option<Efforts> {
    let mut levels: Vec<Choice> = vec![];
    let mut marked = None;
    for told in list(&meta["reasoningEfforts"]) {
        let Some(id) = told["id"].as_str().filter(|id| levels.iter().all(|level| level.id != **id)) else { continue };
        let label = told["label"].as_str().unwrap_or(id).into();
        levels.push(Choice { id: id.into(), label, description: string(&told["description"]) });
        marked = marked.or_else(|| (told["default"] == true).then(|| id.to_string()));
    }
    let current = string(&meta["reasoningEffort"]).filter(|id| levels.iter().any(|level| level.id == *id));
    let default = marked.or(current).or_else(|| Some(levels.first()?.id.clone()));
    levels.reverse();
    (!levels.is_empty()).then_some(Efforts { levels, default })
}

/// A scale that holds for the model at work. Without a default, the agent chooses until the person does.
fn scale(rows: &[Row], current: Option<&str>) -> Option<Efforts> {
    let level = |row: &Row| Choice { id: row.id.clone(), label: row.name.clone(), description: None };
    let mut levels: Vec<_> = rows.iter().filter(|row| row.id != OWN).map(level).collect();
    let first = levels.first()?.id.clone();
    let place = |id: &str| LEVELS.iter().position(|level| *level == id);
    if levels.iter().all(|level| place(&level.id).is_some()) {
        levels.sort_by_key(|level| place(&level.id));
    }
    let marked = rows.iter().find(|row| row.preset && row.id != OWN).map(|row| row.id.clone());
    let chosen = || current.filter(|id| levels.iter().any(|level| level.id == *id)).map(Into::into).or(Some(first));
    let default = marked.or_else(|| if rows.iter().any(|row| row.id == OWN) { None } else { chosen() });
    Some(Efforts { levels, default })
}

impl Controls {
    /// The models it offers. The agent's own is the one a new conversation began on.
    pub fn models(&self, agent: Agent) -> Vec<Model> {
        if agent == Agent::Antigravity { self.catalog() } else { self.offered(agent) }
    }

    pub(super) fn offered(&self, agent: Agent) -> Vec<Model> {
        let scale = self.levels().and_then(|choice| scale(choice.values.as_deref()?, choice.current.as_deref()));
        // Grok lists an option too, and wants its model changed the other way.
        let option = self.choice(Kind::Model).filter(|_| agent != Agent::Grok || self.listed.is_none());
        let Some(option) = option else {
            let Some(listed) = &self.listed else { return vec![] };
            let own = self.own_listed.as_ref().and_then(Option::as_ref).or(listed.current.as_ref());
            let row = |model: &Model| {
                let scale =
                    scale.clone().filter(|_| agent == Agent::Antigravity && listed.current.as_ref() == Some(&model.id));
                Model { default: own == Some(&model.id), effort: model.effort.clone().or(scale), ..model.clone() }
            };
            return listed.models.iter().flatten().map(row).collect();
        };
        let (current, own) = (option.current.as_ref(), self.own_option.as_ref().or(option.current.as_ref()));
        once(option.values.iter().flatten().map(|row| Model {
            id: row.id.clone(),
            name: row.name.clone(),
            default: own == Some(&row.id),
            effort: scale.clone().filter(|_| current == Some(&row.id)),
            ..Model::default()
        }))
    }
}
