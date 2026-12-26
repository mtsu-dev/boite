//! The settings of another machine of the group that an agent may ask about. That machine says how they stand, and
//! says so again when its owner changes one, which closes the card here.

use super::{Settings, asked, settings};
use crate::{
    App, builds,
    error::{Error, Result, refuse},
    group::{
        self, Member,
        ask::{self, SettingChanged, SettingRead},
    },
    mochis::afar,
    store::Tx,
    team::far,
};
use api::{settings::SettingAsk, team::Machine};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What a machine lets the others of its group do on it.
const SHARED: [&str; 3] = ["groupThreads", BOTS, BUILDS];
const BOTS: &str = "groupBots";
pub const BUILDS: &str = "groupBuilds";

#[derive(Serialize, Deserialize)]
pub struct Which {
    key: String,
}

#[derive(Serialize, Deserialize)]
pub struct Stand {
    key: String,
    pub value: bool,
    /// Whether it can do so at all: a machine without a fleet lends itself to no build, whatever its owner wants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub able: Option<bool>,
}

impl Stand {
    /// What the others are told of this machine and [builds].
    pub fn of_builds(value: bool) -> Self {
        Self { key: BUILDS.into(), value, able: Some(builds::has_fleet()) }
    }
}

fn stand(settings: &Settings, key: &str) -> Result<Stand> {
    let value = match key {
        "groupThreads" => settings.group_threads,
        BOTS => settings.group_bots,
        BUILDS => return Ok(Stand::of_builds(settings.group_builds)),
        _ => return Err(Error::Invalid(format!("setting.key: expected {}", SHARED.join(", ")))),
    };
    Ok(Stand { key: key.into(), value, able: None })
}

pub async fn read(app: &'static App, _: Member, Which { key }: Which) -> Result<Stand> {
    app.read(|view| stand(&settings(view)?, &key))
}

/// It changed there.
pub async fn heard(app: &'static App, from: Member, now: Stand) -> Result<Value> {
    app.write(|tx| {
        if now.key == BOTS {
            afar::allowed(tx, &from, now.value)?;
        }
        if now.key == BUILDS {
            builds::told(tx, &from, &now)?;
        }
        settle(tx, &from, &now)
    })?;
    Ok(json!({ "ok": true }))
}

fn settle(tx: &mut Tx, there: &Member, now: &Stand) -> Result<()> {
    asked::close(tx, |setting| match setting {
        SettingAsk::Change { key, machine: Some(machine), .. } => {
            (machine.core_id == there.card.core_id && *key == now.key).then(|| json!(now.value))
        }
        _ => None,
    })
}

/// They changed here. A machine that is off does not hear it.
pub fn changed(tx: &mut Tx, before: &Settings, now: &Settings) -> Result<()> {
    if before.group_bots != now.group_bots {
        afar::opened(tx, now.group_bots)?;
    }
    if before.group_builds != now.group_builds {
        builds::moved(tx)?;
    }
    // That one waits for a machine that is off.
    for key in SHARED.into_iter().filter(|key| *key != BUILDS) {
        let value = stand(now, key)?.value;
        if value == stand(before, key)?.value {
            continue;
        }
        for member in group::others(tx, tx.app)? {
            let news = Stand { key: key.into(), value, able: None };
            tx.then(move |app| {
                drop(host::task::spawn(async move { ask::ask::<SettingChanged>(app, &member, &news).await }));
            });
        }
    }
    Ok(())
}

/// How the setting that an agent asks about stands on the machine it names.
pub async fn ask(app: &'static App, machine: &str, key: Option<&str>) -> Result<(Member, Stand)> {
    let Some(key) = key.filter(|key| SHARED.contains(key)) else {
        let what = key.unwrap_or("a page");
        refuse!("{what} is this machine's own; a card for another machine asks about {}", SHARED.join(", "));
    };
    let there = app.read(|view| far::named(view, machine, "settings.request"))?;
    let name = &there.card.name;
    let stand = match ask::ask::<SettingRead>(app, &there, &Which { key: key.into() }).await {
        Err(Error::Refused(reason)) => refuse!(
            "Boite on {name} cannot answer about {key}: {reason}; the owner updates it in Settings, Machines and updates"
        ),
        stand => stand?,
    };
    if key == BUILDS && stand.able != Some(true) {
        refuse!("{name} has no fleet, so it cannot run the builds of other machines, whatever its owner wants");
    }
    Ok((there, stand))
}

/// Its owner may have changed it before there was a card to close.
pub fn look_again(app: &'static App, there: Member, key: String) {
    host::task::spawn(async move {
        let now = ask::ask::<SettingRead>(app, &there, &Which { key }).await?;
        app.write(|tx| settle(tx, &there, &now))
    });
}

pub fn machine(there: &Member) -> Machine {
    Machine { core_id: there.card.core_id.clone(), name: there.card.name.clone() }
}
