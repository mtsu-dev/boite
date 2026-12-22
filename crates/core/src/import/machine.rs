//! What comes in of the machine: its settings, its agents, the devices it let in, what is being written for conversations
//! that do not exist yet, and what was spent in those that are gone.
//!
//! The old Boite may still run beside this one. So whatever opens this machine to others, shares something or acts on
//! what both have stays off until a person turns it on here, and the log says what that is.

use super::{Old, is_new, mark, used};
use crate::{
    devices::{self, Paired},
    error::{Result, log},
    gateway, limits, providers, settings,
    store::Tx,
    team, token,
};
use api::{AccountId, Time, team::Route};
use serde_json::{Map, Value, json, value::RawValue};
use std::{collections::BTreeMap, fs};

/// The settings that stay off.
const HELD: [&str; 11] = [
    "listenOnLan",
    "publicUrl",
    "remoteAccess",
    "contacts",
    "groupThreads",
    "groupBots",
    "coordinationReach",
    "deviceStream",
    "discordPresence",
    "autoUpdateHarnesses",
    "autoInstallUpdates",
];

/// The devices with a token, then those with a key: a group of machines has a list of these, and each is let in by any
/// of them, seen there or not. The other machines of the group have a row as well, which leads nowhere here.
const DEVICES: &str = "
    WITH bound AS (SELECT names.key AS session, names.value AS name
        FROM settings, json_each(settings.value) AS names WHERE settings.key = 'group:sessions'),
      machines AS (SELECT machine.value AS it FROM settings, json_each(settings.value, '$.cores') AS machine
        WHERE settings.key = 'group' AND NOT coalesce(machine.value ->> 'removed', 0)),
      devices AS (SELECT device.value AS it FROM settings, json_each(settings.value, '$.deviceKeys') AS device
        WHERE settings.key = 'group' AND NOT coalesce(device.value ->> 'removed', 0)
          AND device.value ->> '$.admit.by' IN (SELECT it ->> 'coreId' FROM machines))
    SELECT json_object('id', id, 'client', json_object('name', client_name, 'version', client_version),
      'role', role, 'createdAt', created_at, 'lastSeenAt', last_seen_at, 'current', json('false'), 'key', token_hash)
    FROM sessions WHERE id NOT IN (SELECT session FROM bound)
    UNION ALL
    SELECT json_object('id', coalesce(id, 'ses_' || substr(it ->> 'id', 1, 20)),
      'client', json_object('name', it ->> 'name', 'version', coalesce(client_version, '')), 'role', it ->> 'role',
      'createdAt', it ->> 'at', 'lastSeenAt', coalesce(last_seen_at, it ->> 'at'), 'current', json('false'),
      'key', 'device:' || (it ->> 'id'), 'publicKey', it ->> 'publicKey')
    FROM devices LEFT JOIN bound ON name = 'key:' || (it ->> 'id') LEFT JOIN sessions ON id = session";

/// The turns that no conversation has any more, and those of the ones that stay there, as `usage::keep` leaves a turn.
fn spent() -> String {
    let usage = used("provider");
    format!(
        "WITH left_there AS (SELECT threads.id, provider_id, model
             FROM threads LEFT JOIN projects ON projects.id = project_id
             WHERE NOT coalesce(incognito, 0)
               AND (removed_at IS NOT NULL OR threads.id IN (SELECT thread_id FROM thread_deletions))),
           spent AS (SELECT finished_at, usage, provider_id AS provider, model FROM removed_turn_usage
             UNION ALL
             SELECT finished_at, usage, iif(execution IS NULL, provider_id, execution ->> 'providerId'),
               iif(execution IS NULL, model, coalesce(execution ->> 'effectiveModel', execution ->> 'model'))
             FROM left_there JOIN turns ON thread_id = left_there.id WHERE finished_at IS NOT NULL)
         SELECT json_object('finishedAt', finished_at, 'usage', {usage},
           'execution', json_object('providerId', provider, 'model', model)) FROM spent"
    )
}

impl Old {
    /// Each thing once, before the core serves.
    pub(super) fn machine(&self) -> Result<()> {
        let (chosen, held) = self.chosen()?;
        let switches = self.setting::<BTreeMap<String, bool>>("provider-switches")?;
        let asked = self.setting::<BTreeMap<AccountId, bool>>("quota-accounts")?;
        let unasked = asked.into_iter().filter(|(_, is_on)| !is_on).map(|(id, _)| id).collect::<Vec<_>>();
        let route = self.setting::<Option<Route>>("delegation-default-route")?;
        let key = self.setting::<Option<String>>("subscription-proxy-key")?;
        let key = key.map_or(Value::Null, |text| json!({ "text": text, "revision": token::new() }));
        let devices = self.beside::<Paired>("a paired device", DEVICES, [])?;
        self.app.write(|tx| {
            if is_new(tx, "settings")? {
                under(tx, settings::DOCUMENT, chosen.into())?;
                under(tx, providers::SWITCHES, json!(switches))?;
                under(tx, limits::OFF, json!(unasked))?;
                under(tx, team::DEFAULT_ROUTE, json!(route))?;
                under(tx, gateway::KEY, key)?;
                self.agents()?;
                if !held.is_empty() {
                    log!("import: these settings stay off until you turn them on here: {}", held.join(", "));
                }
            }
            for device in devices {
                if is_new(tx, device.session.id)? {
                    devices::take_over(tx, &device)?;
                }
            }
            Ok(())
        })?;
        let drafts = "SELECT json_quote(id) FROM composer_records WHERE section = 'drafts'";
        self.rows::<String>(drafts, [])?.iter().try_for_each(|id| self.draft("drafts", id))
    }

    /// The settings that a person chose, and those of them that stay off.
    fn chosen(&self) -> Result<(Map<String, Value>, Vec<&'static str>)> {
        let mut chosen = self.setting::<Map<String, Value>>("settings")?;
        let mut held = vec![];
        for name in HELD {
            let value = chosen.remove(name).unwrap_or_default();
            held.extend((!value.is_null() && value != json!(false)).then_some(name));
        }
        // This build runs no gateway of its own.
        if chosen.get("subscriptionProxy").is_some_and(|proxy| proxy["mode"] == "local") {
            chosen.remove("subscriptionProxy");
            held.push("subscriptionProxy");
        }
        Ok((chosen, held))
    }

    /// The agents that a person described, a file each.
    fn agents(&self) -> Result<()> {
        let ours = self.app.dir.join("providers");
        for file in fs::read_dir(self.folder.join("providers")).into_iter().flatten() {
            let file = file?.path();
            let Some(name) = file.file_name().filter(|_| file.extension().is_some_and(|it| it == "json")) else {
                continue;
            };
            fs::create_dir_all(&ours)?;
            if !ours.join(name).exists()
                && let Err(error) = fs::copy(&file, ours.join(name))
            {
                log!("import: the agent {} stays there: {error}", name.display());
            }
        }
        Ok(())
    }

    /// Brings in what the turns used whose conversations do not come, so that a year of spending is a whole one.
    pub(super) fn spent(&self) -> Result<()> {
        if self.app.read(|view| Ok(view.document::<Option<Time>>(&mark("spent"))?.is_some()))? {
            return Ok(());
        }
        let turns = self.beside::<Box<RawValue>>("what a turn used", &spent(), [])?;
        self.app.write(|tx| {
            is_new(tx, "spent")?;
            let sql = "INSERT INTO turns (data) VALUES (?1)";
            turns.iter().try_for_each(|turn| tx.execute(sql, [turn.get()]).map(drop))
        })
    }
}

/// Writes a document of the old Boite under what was chosen here already.
fn under(tx: &mut Tx, name: &str, there: Value) -> Result<()> {
    if there.is_null() {
        return Ok(());
    }
    let value = match (tx.document::<Option<Value>>(name)?, there) {
        (Some(Value::Object(here)), Value::Object(mut there)) => {
            there.extend(here);
            Value::Object(there)
        }
        (here, there) => here.unwrap_or(there),
    };
    tx.put_document(name, &value)
}
