//! The model, the effort and the permission mode of a conversation: what the agent offers, and what it is on.
//!
//! An agent lists what it lets a client choose, either as `configOptions` that all change the same way, or as `modes`
//! and `models` with a method of their own.

mod models;
mod steps;

use super::{Agent, antigravity};
use crate::{
    Event, Out, Session,
    read::{list, string},
};
use api::{logs::Level, providers::Model};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};
use std::{collections::BTreeSet, mem::take};
pub use steps::{After, Next, Set};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Control {
    Model,
    Effort,
    Mode,
}

/// An option of the agent, and its values in its own order.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Choice {
    id: String,
    kind: Kind,
    /// Not known when another conversation said what there is.
    current: Option<String>,
    /// `None` once the list was too long to keep: the agent then says itself what it does not know.
    #[serde(serialize_with = "short")]
    values: Option<Vec<Row>>,
}

/// Agents list hundreds of models, and what is known of a conversation is written down all the time.
const LISTED: usize = 64;

fn short<S: Serializer>(values: &Option<Vec<Row>>, to: S) -> Result<S::Ok, S::Error> {
    values.as_ref().filter(|values| values.len() <= LISTED).serialize(to)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Model,
    /// The protocol's own word for the effort.
    Level,
    /// That of Vibe.
    Thinking,
    Mode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Row {
    id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    /// The agent marks it as its own choice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    preset: bool,
}

/// The models of an agent that has a method for them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Listed {
    current: Option<String>,
    /// The effort the current one is on, which only Grok says.
    effort: Option<String>,
    #[serde(serialize_with = "few")]
    models: Option<Vec<Model>>,
}

fn few<S: Serializer>(models: &Option<Vec<Model>>, to: S) -> Result<S::Ok, S::Error> {
    models.as_ref().filter(|models| models.len() <= LISTED).serialize(to)
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    /// It listed options, whatever they are for.
    has_options: bool,
    choices: Vec<Choice>,
    listed: Option<Listed>,
    modes: Vec<String>,
    mode: Option<String>,
    /// What this process was last asked for, when it was asked: `Some(None)` is the agent's own.
    model: Option<Option<String>>,
    effort: Option<Option<String>>,
    /// The model the agent chose for itself, as an option and as a list say it. `Some(None)` is an agent that has none.
    own_option: Option<String>,
    own_listed: Option<Option<String>>,
    /// The efforts it refused once.
    refused: BTreeSet<String>,
    /// The effort that goes with the model of Antigravity that was chosen, in its own words.
    planned: Option<String>,
    /// It was said once that no mode, or no level, is the one that is wanted.
    said_mode: bool,
    said_level: bool,
    /// What the log has to hold, until it is [told](Self::tell).
    #[serde(skip)]
    notes: Vec<String>,
}

/// What a new conversation said of the agent, for those that say nothing.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    options: Vec<Offered>,
    own_option: Option<String>,
    /// `Some(None)` is an agent that names none, which JSON alone would lose.
    own_listed: Vec<Option<String>>,
}

#[derive(Serialize, Deserialize)]
struct Offered {
    id: String,
    kind: Kind,
    values: Vec<Row>,
}

impl Controls {
    pub fn new(known: &Value) -> Self {
        let Known { options, own_option, mut own_listed } = Known::deserialize(known).unwrap_or_default();
        let option = |Offered { id, kind, values }| Choice { id, kind, current: None, values: Some(values) };
        let choices = options.into_iter().map(option).collect::<Vec<_>>();
        Self { has_options: !choices.is_empty(), choices, own_option, own_listed: own_listed.pop(), ..Self::default() }
    }

    /// What this conversation said, for the next ones of the account.
    pub fn known(&self) -> Value {
        let option = |choice: &Choice| {
            let rows = choice.values.iter().flatten().map(|row| Row { name: String::new(), ..row.clone() });
            Offered { id: choice.id.clone(), kind: choice.kind, values: rows.collect() }
        };
        json!(Known {
            options: self.choices.iter().map(option).collect(),
            own_option: self.own_option.clone(),
            own_listed: self.own_listed.iter().cloned().collect(),
        })
    }

    /// What a conversation says as it opens. A new one is on the agent's own model.
    pub fn open(&mut self, told: &Value, is_new: bool, agent: Agent) {
        self.read(told, agent);
        if let Some(modes) = told["modes"].as_object() {
            self.modes = list(&modes["availableModes"]).filter_map(|mode| string(&mode["id"])).collect();
            self.mode = modes.get("currentModeId").and_then(string);
        }
        if is_new {
            self.own_listed = Some(self.listed.as_ref().and_then(|listed| listed.current.clone()));
            self.own_option =
                self.choice(Kind::Model).and_then(|choice| choice.current.clone()).or(self.own_option.take());
        }
    }

    /// What another conversation, opened only to ask, says of the agent. Which model this one is on stays unknown.
    pub fn learn(&mut self, told: &Value, agent: Agent) {
        let mut other = Self::default();
        other.open(told, true, agent);
        if !self.has_options {
            self.has_options = other.has_options;
            self.choices = other.choices.into_iter().map(|choice| Choice { current: None, ..choice }).collect();
        }
        if self.listed.is_none() {
            self.listed = other.listed.map(|listed| Listed { current: None, effort: None, ..listed });
        }
        self.own_option = self.own_option.take().or(other.own_option);
        self.own_listed = self.own_listed.take().or(other.own_listed);
    }

    /// The options of an answer, which are all there are.
    fn read(&mut self, told: &Value, agent: Agent) {
        if list(&told["configOptions"]).next().is_some() {
            self.has_options = true;
            self.choices = list(&told["configOptions"]).filter_map(choice).collect();
        }
        if list(&told["models"]["availableModels"]).next().is_some() {
            let current = string(&told["models"]["currentModelId"]).filter(|id| !id.is_empty());
            let entry = list(&told["models"]["availableModels"]).find(|entry| string(&entry["modelId"]) == current);
            let effort = entry.and_then(|entry| string(&entry["_meta"]["reasoningEffort"]));
            self.listed = Some(Listed { current, effort, models: Some(models::listed(told, agent)) });
        }
    }

    /// Options that changed by themselves. The rest stands.
    pub fn changed(&mut self, told: &Value) {
        let before = self.current();
        for choice in list(&told["configOptions"]).filter_map(choice) {
            self.has_options = true;
            match self.choices.iter_mut().find(|known| known.id == choice.id) {
                Some(known) => *known = choice,
                None => self.choices.push(choice),
            }
        }
        let after = self.current();
        // What was asked for is so no more.
        if before.0 != after.0 {
            (self.model, self.effort) = (None, None);
        }
        if before.1 != after.1 {
            self.effort = None;
        }
    }

    pub fn moved(&mut self, told: &Value, out: &mut Out) {
        if let Some(mode) = string(&told["currentModeId"]) {
            out.event(Event::Log(Level::Info, format!("acp: the agent switched to the session mode {mode}")));
            self.mode = Some(mode);
        }
    }

    pub fn tell(&mut self, out: &mut Out) {
        take(&mut self.notes).into_iter().for_each(|note| out.event(Event::Log(Level::Warn, format!("acp: {note}"))));
    }

    fn choice(&self, kind: Kind) -> Option<&Choice> {
        self.choices.iter().find(|choice| choice.kind == kind)
    }

    fn levels(&self) -> Option<&Choice> {
        self.choice(Kind::Level).or_else(|| self.choice(Kind::Thinking))
    }

    fn current(&self) -> (Option<String>, Option<String>) {
        let of = |choice: Option<&Choice>| choice.and_then(|choice| choice.current.clone());
        (of(self.choice(Kind::Model)), of(self.levels()))
    }

    /// The model it is on, once it said so.
    pub fn model(&self, agent: Agent) -> Option<&str> {
        let option = self.choice(Kind::Model).filter(|_| agent != Agent::Grok);
        match option {
            Some(choice) => choice.current.as_deref(),
            None => match &self.model {
                Some(Some(asked)) => Some(asked),
                Some(None) | None => self.listed.as_ref()?.current.as_deref(),
            },
        }
    }

    /// Whether another conversation has to say what this one did not: which model is the agent's own, or what there is to
    /// choose from.
    pub fn lacks(&self, wanted: &Session, resumed: bool, agent: Agent) -> bool {
        if agent == Agent::Grok {
            return false;
        }
        let option = self.choice(Kind::Model).is_some();
        let knows = if option { self.own_option.is_some() } else { self.own_listed.is_some() };
        let takes_own = !option || agent == Agent::Antigravity;
        let own = wanted.asked_model().is_none() && (wanted.model.is_some() || agent == Agent::Antigravity);
        let blind = resumed && !self.has_options;
        let asks = wanted.effort.is_some() || wanted.asked_model().is_some() && self.listed.is_none();
        own && takes_own && !knows && (self.listed.is_some() || resumed) || blind && asks
    }

    /// The names it gives its models are of no use once they were told.
    pub fn forget_names(&mut self, agent: Agent) {
        if agent == Agent::Antigravity {
            return;
        }
        if let Some(choice) = self.choices.iter_mut().find(|choice| choice.kind == Kind::Model) {
            choice.values.iter_mut().flatten().for_each(|row| row.name.clear());
        }
        self.listed.iter_mut().flat_map(|listed| &mut listed.models).flatten().for_each(|model| {
            *model = Model { id: take(&mut model.id), ..Model::default() };
        });
    }

    /// The models of Antigravity, as they are shown.
    fn catalog(&self) -> Vec<Model> {
        let (option, listed) = (self.choice(Kind::Model), self.listed.as_ref());
        let of_list = || listed.and_then(|listed| listed.models.clone()).unwrap_or_default();
        let preset = option.and_then(|option| option.values.as_ref()).into_iter().flatten().filter(|row| row.preset);
        let preset = preset.map(|row| row.id.clone()).collect();
        let (rows, old) = if option.is_some() {
            (self.offered(Agent::Antigravity), of_list())
        } else {
            (self.offered(Agent::Antigravity), vec![])
        };
        antigravity::models::catalog(&rows, &old, &preset)
    }
}

fn choice(told: &Value) -> Option<Choice> {
    let kind = match told["category"].as_str()? {
        "model" => Kind::Model,
        "thought_level" => Kind::Level,
        "thinking" => Kind::Thinking,
        "mode" => Kind::Mode,
        _ => return None,
    };
    let row = |value: &Value| {
        let id = value["value"].as_str()?;
        let name = value["name"].as_str().unwrap_or(id).into();
        Some(Row { id: id.into(), name, preset: value["_meta"]["default"] == true })
    };
    let values = list(&told["options"]).flat_map(group).filter_map(row).collect();
    Some(Choice { id: string(&told["id"])?, kind, current: Some(string(&told["currentValue"])?), values: Some(values) })
}

/// The values of an option come by groups or not.
fn group(entry: &Value) -> Vec<&Value> {
    if entry["options"].is_array() { list(&entry["options"]).collect() } else { vec![entry] }
}
