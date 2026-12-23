//! What to ask of an agent before its prompt, one request at a time, and what its answers mean.

use super::{Agent, Choice, Control, Controls, Kind, antigravity::models::plan, models::OWN};
use crate::{Session, read::list, rpc::Fault};
use api::threads::PermissionMode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{mem::replace, time::Duration};

/// How long to wait before each new try of a model the agent did not list: it may still be loading it.
const AGAIN: [u64; 4] = [250, 500, 1000, 1500];

/// A value to ask for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Set {
    pub control: Control,
    value: String,
    /// The option that takes it. Without one, there is a method for it.
    option: Option<String>,
    /// What Grok is told with the model.
    effort: Option<String>,
    tries: Option<usize>,
    /// Its answer has to say that it is so.
    confirms: bool,
    /// The agent would answer the prompt as something else than what was asked for.
    matters: bool,
}

pub enum Next {
    Nothing,
    Ask(Set),
    Refuse(String),
}

/// What follows an answer.
pub enum After {
    Go,
    Ask(Set),
    /// The same again, once it has had some time.
    Wait(Set, Duration),
    Refuse(String),
}

impl Set {
    fn new(control: Control, value: &str, option: Option<&str>) -> Self {
        let (value, option) = (value.into(), option.map(Into::into));
        Self { control, value, option, effort: None, tries: None, confirms: false, matters: true }
    }

    pub fn request(&self) -> (&'static str, Value) {
        let value = &self.value;
        match (&self.option, self.control, &self.effort) {
            (Some(option), ..) => ("session/set_config_option", json!({ "configId": option, "value": value })),
            (None, Control::Mode, _) => ("session/set_mode", json!({ "modeId": value })),
            (None, _, None) => ("session/set_model", json!({ "modelId": value })),
            (None, _, Some(effort)) => {
                ("session/set_model", json!({ "modelId": value, "_meta": { "reasoningEffort": effort } }))
            }
        }
    }
}

impl Controls {
    /// What a control needs to be as the session wants it.
    pub fn next(&mut self, control: Control, wanted: &Session, agent: Agent) -> Next {
        match (control, agent) {
            (Control::Mode, _) => self.next_mode(wanted, agent),
            (Control::Model, Agent::Antigravity) => self.next_planned(wanted),
            (Control::Model, _) if wanted.protected.is_some() => self.next_held(wanted),
            (Control::Model, _) if agent == Agent::Grok || self.choice(Kind::Model).is_none() => {
                self.next_listed(wanted, agent)
            }
            (Control::Model, _) => self.next_model(wanted),
            (Control::Effort, Agent::Grok) => Next::Nothing,
            (Control::Effort, _) => self.next_effort(wanted, agent),
        }
    }

    /// The model, for an agent that has a method for it. Grok takes the effort with it.
    fn next_listed(&mut self, wanted: &Session, agent: Agent) -> Next {
        let own = self.own_listed.clone().flatten();
        if agent != Agent::Grok && self.listed.is_none() && own.is_none() {
            return Next::Nothing;
        }
        let asked = wanted.asked_model().map(String::from);
        let named = asked.or(own.filter(|_| agent != Agent::Grok));
        let effort = wanted.effort.clone().filter(|effort| agent == Agent::Grok && !effort.is_empty());
        let (current, on) =
            self.listed.as_ref().map_or((None, None), |listed| (listed.current.clone(), listed.effort.clone()));
        let is_named = named.is_some();
        let Some(model) = named.or_else(|| current.clone().filter(|_| effort.is_some())) else { return Next::Nothing };
        let is_so = agent != Agent::Grok || self.effort.as_ref() == Some(&effort);
        if self.model.as_ref() == Some(&Some(model.clone())) && is_so {
            return Next::Nothing;
        }
        let is_there = self.model.is_none() && current.as_ref() == Some(&model) && (effort.is_none() || effort == on);
        let before = self.model.clone().unwrap_or(current);
        let set = Set {
            matters: is_named && before.as_ref() != Some(&model),
            effort,
            ..Set::new(Control::Model, &model, None)
        };
        if is_there {
            self.took(&set);
            return Next::Nothing;
        }
        Next::Ask(set)
    }

    /// The model, for an agent that has an option for it.
    fn next_model(&mut self, wanted: &Session) -> Next {
        let asked = wanted.asked_model().map(String::from);
        if self.model.as_ref() == Some(&asked) {
            return Next::Nothing;
        }
        // It was moved off its own model, which it has to be asked for by its name.
        let back = self.own_option.clone().filter(|_| self.model.is_some());
        let Some(model) = asked.clone().or(back) else {
            self.model = Some(None);
            return Next::Nothing;
        };
        let Some(option) = self.choice(Kind::Model) else { return Next::Nothing };
        if option.current.as_ref() == Some(&model) {
            self.model = Some(asked);
            return Next::Nothing;
        }
        let set = Set::new(Control::Model, &model, Some(&option.id));
        let Some(values) = &option.values else { return Next::Ask(set) };
        let is_added = wanted.added.as_ref().is_some_and(|added| !added.is_empty() && model.starts_with(added));
        if values.iter().any(|row| row.id == model) {
            Next::Ask(set)
        } else if is_added || values.is_empty() {
            Next::Ask(Set { tries: Some(0), ..set })
        } else {
            let offers = values.iter().map(|row| &*row.id).collect::<Vec<_>>().join(", ");
            Next::Refuse(format!("thread.model: {} offers no model {model}; it offers {offers}", wanted.called))
        }
    }

    /// The same for one that is held in: it has to offer the model, and to say that it is on it.
    fn next_held(&mut self, wanted: &Session) -> Next {
        let next = match self.choice(Kind::Model) {
            Some(_) => self.next_model(wanted),
            None => wanted.asked_model().map_or(Next::Nothing, |_| Next::Refuse(String::new())),
        };
        match next {
            Next::Ask(set) => Next::Ask(Set { confirms: true, ..set }),
            Next::Refuse(_) => {
                let model = wanted.asked_model().unwrap_or_default();
                Next::Refuse(format!("execution.acp.model: native agent offers no confirmed model {model}"))
            }
            Next::Nothing => Next::Nothing,
        }
    }

    /// The model of Antigravity, whose name may say the effort.
    fn next_planned(&mut self, wanted: &Session) -> Next {
        self.planned = None;
        let option = self.choice(Kind::Model);
        let own = if option.is_some() { self.own_option.clone() } else { self.own_listed.clone().flatten() };
        let effort = wanted.effort.as_deref();
        let Some(model) = wanted.asked_model().map(String::from).or(own) else {
            return match effort {
                Some(_) => Next::Refuse("thread.effort: Antigravity did not identify the account model".into()),
                None => Next::Nothing,
            };
        };
        let values: Vec<_> = match (option, &self.listed) {
            (Some(option), _) => option.values.iter().flatten().map(|row| row.id.clone()).collect(),
            (None, Some(listed)) => listed.models.iter().flatten().map(|model| model.id.clone()).collect(),
            (None, None) => vec![],
        };
        let current = self.model(Agent::Antigravity).map(String::from);
        let on = current.as_deref().filter(|_| self.levels().is_some());
        let plan = match plan(&self.catalog(), &values, &model, effort, on) {
            Ok(plan) => plan,
            Err(why) => return Next::Refuse(why),
        };
        let option = option.map(|option| option.id.clone());
        self.planned = plan.effort;
        if current.as_ref() == Some(&plan.model) {
            self.model = Some(Some(plan.model));
            return Next::Nothing;
        }
        Next::Ask(Set { confirms: option.is_some(), ..Set::new(Control::Model, &plan.model, option.as_deref()) })
    }

    fn next_effort(&mut self, wanted: &Session, agent: Agent) -> Next {
        let strict = agent == Agent::Antigravity;
        let effort =
            if strict { self.planned.clone() } else { wanted.effort.clone().filter(|effort| !effort.is_empty()) };
        if strict && effort.is_none() || !strict && self.effort.as_ref() == Some(&effort) {
            return Next::Nothing;
        }
        let Some(choice) = self.levels() else {
            return match effort {
                Some(level) if strict => {
                    Next::Refuse(format!("thread.effort: {} offers no thought_level {level}", wanted.called))
                }
                Some(_) | None => Next::Nothing,
            };
        };
        let has = |level: &str| choice.values.iter().flatten().any(|row| row.id == level);
        // An agent that lists its own choice among the levels keeps the last one it was asked for.
        let own = || Some(OWN.to_string()).filter(|own| choice.kind == Kind::Level && has(own));
        let Some(level) = effort.clone().or_else(own) else { return Next::Nothing };
        if choice.current.as_ref() == Some(&level) {
            self.effort = Some(effort);
            return Next::Nothing;
        }
        let is_there = has(&level);
        if !is_there || self.refused.contains(&level) {
            if strict {
                return Next::Refuse(format!("thread.effort: {} offers no thought_level {level}", wanted.called));
            }
            if !is_there && !replace(&mut self.said_level, true) {
                self.notes.push(format!("the agent offers no thought_level option with the value {level}"));
            }
            return Next::Nothing;
        }
        let set = Set::new(Control::Effort, &level, Some(&choice.id));
        Next::Ask(Set { effort, confirms: strict, matters: strict, ..set })
    }

    fn next_mode(&mut self, wanted: &Session, agent: Agent) -> Next {
        // It has it as an argument.
        if agent == Agent::Grok {
            return Next::Nothing;
        }
        let (option, current, named) = self.named_mode(wanted);
        let Some(mode) = named else {
            let wire = json!(wanted.permission_mode);
            let mode = wire.as_str().unwrap_or_default();
            if wanted.strict {
                let why = format!("execution.acp.permissionMode: native agent offers no exact mode for {mode}");
                return Next::Refuse(why);
            }
            let offers = self.offered_modes(option).map(|mode| &**mode).collect::<Vec<_>>().join(", ");
            let offers = if offers.is_empty() { "none" } else { &offers };
            let note = format!("no session mode matches the permission mode {mode}; the agent offers {offers}");
            if !replace(&mut self.said_mode, true) {
                self.notes.push(note);
            }
            return Next::Nothing;
        };
        if current == Some(mode) {
            return Next::Nothing;
        }
        let set = Set::new(Control::Mode, mode, option.map(|option| &*option.id));
        Next::Ask(Set { matters: wanted.strict, confirms: wanted.strict && option.is_some(), ..set })
    }

    /// The modes there are, by the option that sets them if there is one.
    fn offered_modes<'a>(&'a self, option: Option<&'a Choice>) -> impl Iterator<Item = &'a String> {
        let rows = option.and_then(|option| option.values.as_ref()).into_iter().flatten().map(|row| &row.id);
        rows.chain(self.modes.iter().filter(move |_| option.is_none()))
    }

    /// The option that sets the mode, if there is one, the mode it is in, and what the agent calls the one that is wanted.
    fn named_mode(&self, wanted: &Session) -> (Option<&Choice>, Option<&String>, Option<&String>) {
        let option = self.choice(Kind::Mode).filter(|_| self.modes.is_empty());
        let current = option.map_or(self.mode.as_ref(), |option| option.current.as_ref());
        let named = |name: &str| self.offered_modes(option).find(|mode| plain(mode) == plain(name));
        (option, current, modes(wanted.permission_mode).find_map(named))
    }

    /// The same while a prompt runs: what to ask for, or nothing when it is so already. `None` when it has to wait.
    pub fn meanwhile(&mut self, control: Control, wanted: &Session, agent: Agent) -> Option<Option<Set>> {
        if agent == Agent::Antigravity {
            self.planned.clone_from(&wanted.effort);
        }
        match self.next(control, wanted, agent) {
            Next::Ask(set) => Some(Some(set)),
            Next::Refuse(_) => None,
            Next::Nothing => {
                let is_so = match control {
                    Control::Mode => agent != Agent::Grok && self.named_mode(wanted).2.is_some(),
                    Control::Model | Control::Effort => self.effort.as_ref() == Some(&wanted.effort),
                };
                is_so.then_some(None)
            }
        }
    }

    /// What it means that the agent answered so.
    pub fn answered(&mut self, set: Set, told: Result<Value, Fault>, wanted: &Session, agent: Agent) -> After {
        let failure = match told {
            Ok(told) => {
                self.read(&told, agent);
                let is_so = !set.confirms
                    || list(&told["configOptions"]).any(|option| {
                        option["id"].as_str() == set.option.as_deref() && option["currentValue"] == *set.value
                    });
                if is_so {
                    self.took(&set);
                    return After::Go;
                }
                format!("native agent did not confirm {}", set.value)
            }
            Err(fault) => words(&fault),
        };
        let (name, value) = (&wanted.called, &set.value);
        match set.control {
            Control::Model if set.effort.is_some() => {
                let effort = set.effort.as_deref().unwrap_or_default();
                self.notes.push(format!("the agent refused the effort {effort} on {value}: {failure}"));
                if set.matters { After::Ask(Set { effort: None, ..set }) } else { After::Go }
            }
            Control::Model if set.matters => {
                let tries = set.tries.unwrap_or(AGAIN.len());
                let is_empty =
                    self.choice(Kind::Model).is_some_and(|option| option.values.as_ref().is_some_and(Vec::is_empty));
                if let Some(wait) = AGAIN.get(tries) {
                    After::Wait(Set { tries: Some(tries + 1), ..set }, Duration::from_millis(*wait))
                } else if wanted.protected.is_some() {
                    After::Refuse(format!("execution.acp.model: native agent refused {value}: {failure}"))
                } else if set.tries.is_some() && is_empty {
                    After::Refuse(format!(
                        "thread.model: {name} lists no models at all, so its model list did not load: check its \
                         configuration or reinstall it in Settings, Providers. Asking for {value} anyway failed: {failure}"
                    ))
                } else {
                    After::Refuse(format!("thread.model: {name} refused the model {value}: {failure}"))
                }
            }
            Control::Effort if set.matters => {
                After::Refuse(format!("thread.effort: {name} refused the thought_level {value}"))
            }
            Control::Mode if set.matters => {
                After::Refuse(format!("execution.acp.permissionMode: native agent refused {value}: {failure}"))
            }
            Control::Effort => {
                self.notes.push(format!("the agent refused the thought_level {value}: {failure}"));
                self.refused.insert(set.value);
                After::Go
            }
            Control::Mode => {
                self.notes.push(format!("the agent refused the session mode {value}: {failure}"));
                After::Go
            }
            Control::Model => After::Go,
        }
    }

    fn took(&mut self, set: &Set) {
        let option = self.choices.iter_mut().find(|choice| Some(&choice.id) == set.option.as_ref());
        if let Some(option) = option {
            option.current = Some(set.value.clone());
        }
        match set.control {
            Control::Mode if set.option.is_none() => self.mode = Some(set.value.clone()),
            Control::Mode => {}
            Control::Effort => self.effort = Some(set.effort.clone()),
            Control::Model => {
                // Another model may have put the effort back.
                self.effort = set.option.is_none().then(|| set.effort.clone());
                let is_own = self.own_option.as_ref() == Some(&set.value) && set.option.is_some();
                self.model = Some((!is_own).then(|| set.value.clone()));
            }
        }
    }
}

/// What a request was refused with. A bare failure hides its reason.
fn words(fault: &Fault) -> String {
    match fault.data["details"].as_str() {
        Some(details) if fault.message == "Internal error" => format!("{}: {details}", fault.message),
        _ => fault.message.clone(),
    }
}

/// The names agents give a permission mode, the closest first. All but a plan end on the one where the agent works: what
/// it asks there is answered as the person wants.
fn modes(mode: PermissionMode) -> impl Iterator<Item = &'static str> {
    let names = match mode {
        PermissionMode::Default => "default build normal ask",
        PermissionMode::AcceptEdits => "acceptEdits autoEdit default build normal",
        PermissionMode::BypassPermissions => "bypassPermissions yolo auto autoApprove default build normal",
        PermissionMode::Yolo => "yolo bypassPermissions auto autoApprove default build normal",
        PermissionMode::Plan => "plan",
        PermissionMode::DontAsk => "dontAsk bypassPermissions yolo auto autoApprove default build normal",
    };
    names.split_whitespace()
}

/// `auto_edit`, `accept-edits` and `acceptEdits` are written one way.
fn plain(name: &str) -> String {
    name.chars().filter(|it| !"_-".contains(*it)).collect::<String>().to_lowercase()
}
