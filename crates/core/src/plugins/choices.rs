//! What the owner chose for a plugin: whether it is on, what it may do, its settings and what of it starts by itself.
//! They are kept apart from what is installed, so an update that asks for more brings nothing they did not tick.

use super::{brings, gateway, settings};
use crate::{
    App,
    error::{Error, Result},
    store::{Db, Document},
};
use api::plugins::{Manifest, Values, permissions::Permission};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choices {
    #[serde(skip_serializing_if = "api::is_false")]
    pub is_off: bool,
    /// Of what it asks for. None for one that asked nobody: it has it all.
    #[serde(skip_serializing_if = "api::none")]
    pub grants: Option<Vec<Permission>>,
    /// What differs from what the manifest says.
    #[serde(skip_serializing_if = "Values::is_empty")]
    pub values: Values,
    pub app: Runs,
    pub gateway: Runs,
    /// Where its gateway listened last. It outlives the plugin, for the agents know the address.
    #[serde(skip_serializing_if = "api::none")]
    pub port: Option<u16>,
    /// Its gateway that runs.
    #[serde(skip_serializing_if = "api::none")]
    pub left: Option<gateway::Left>,
}

/// When a program of a plugin runs.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Runs {
    pub enabled: bool,
    /// Whether it starts with the core.
    pub autostart: bool,
}

impl Default for Runs {
    fn default() -> Self {
        Self { enabled: true, autostart: true }
    }
}

impl Document for Choices {
    const NAME: &'static str = "plugin";
    type Id = String;
}

impl Choices {
    /// What its token reaches: what it asks for, as far as the owner agreed.
    pub fn granted(&self, manifest: &Manifest) -> Vec<Permission> {
        let asked = brings::permissions(manifest).iter().copied();
        asked.filter(|one| self.grants.as_ref().is_none_or(|grants| grants.contains(one))).collect()
    }

    /// What an install leaves granted when nobody said. The first one gives what is asked for, and an update nothing
    /// new. `before` is what the version before asked for.
    pub fn carried(&self, before: Option<&Manifest>, now: &Manifest) -> Vec<Permission> {
        let asked = brings::permissions(now).iter().copied();
        match before.filter(|before| before.schema != 1) {
            Some(before) => {
                let kept = self.grants.as_deref().unwrap_or(brings::permissions(before));
                asked.filter(|one| kept.contains(one)).collect()
            }
            None => asked.collect(),
        }
    }

    pub fn values(&self, manifest: &Manifest) -> Values {
        settings::values(settings::declared(manifest), &self.values)
    }
}

pub fn of(app: &'static App, id: &str) -> Result<Choices> {
    app.read(|view| Choices::of(view, id.into()))
}

pub fn change(app: &'static App, id: &str, change: impl FnOnce(&mut Choices) -> Result<()>) -> Result<()> {
    app.write(|tx| {
        let mut chosen = Choices::of(tx, id.into())?;
        change(&mut chosen)?;
        chosen.put(tx, id.into())
    })
}

pub fn is_off(db: &Db, id: &str) -> Result<bool> {
    Ok(Choices::of(db, id.into())?.is_off)
}

/// Those that the owner ticked, if they are distinct and all asked for.
pub fn ticked(grants: &Value, manifest: &Manifest) -> Result<Vec<Permission>> {
    let asked = brings::permissions(manifest);
    let names: Vec<_> = asked.iter().map(|one| one.name()).collect();
    let names = if names.is_empty() { "none".into() } else { names.join(", ") };
    let expected = format!("an array of distinct permissions {} asks for: {names}", manifest.id);
    let Value::Array(grants) = grants else {
        return Err(Error::Invalid(format!("grants must be {expected}")));
    };
    let mut ticked = vec![];
    for (at, grant) in grants.iter().enumerate() {
        let known = asked.iter().find(|one| grant.as_str() == Some(one.name()));
        let Some(one) = known.filter(|one| !ticked.contains(*one)) else {
            let text = format!("grants[{at}] must be one of {expected}; got {grant}");
            return Err(Error::Wrong(text, json!({ "field": format!("grants[{at}]"), "expected": expected })));
        };
        ticked.push(*one);
    }
    Ok(ticked)
}
