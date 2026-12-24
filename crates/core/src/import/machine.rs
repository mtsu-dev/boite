//! What comes in of the machine: its settings, its agents, the devices it let in, what is being written for conversations
//! that do not exist yet, and what was spent in those that are gone.
//!
//! On a trial the old Boite may still run beside this one. So whatever opens this machine to others, shares something or
//! acts on what both have stays off until a person turns it on here, and the log says what that is.

use super::{
    Import, JOURNAL, Mode, Old, journal,
    marks::{is_here, is_new, mark},
    rows,
};
use crate::{
    accounts::{self, linked},
    brain,
    devices::{self, Paired},
    error::{Error, Result, log},
    gateway,
    keys::Former,
    limits, mochis, providers, settings,
    store::{Db, Tx},
    token, transcripts,
    usage::UNSURE,
    whips::{self, Crack},
    windows, workflows,
};
use api::{
    AccountId, ProjectId, Time,
    brain::{AutoPull, Config},
    mochis::Limits,
    windows::AllowedApp,
    workflows::Template,
};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Map, Value, json, value::RawValue};
use std::{collections::BTreeMap, ffi::OsStr, fs, path::Path, time::Duration};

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

/// The devices that have a token of this machine. One with a key comes back by itself, if this core takes the place of
/// the old one in its group. The other machines of the group have a row as well, which leads nowhere here. Where the
/// notifications of a device go only means something to who has the keys that they were asked for with, `?1`.
const DEVICES: &str = "
    SELECT json_object('id', id, 'client', json_object('name', client_name, 'version', client_version),
      'role', role, 'createdAt', created_at, 'lastSeenAt', last_seen_at, 'current', json('false'), 'key', token_hash,
      'push', json((SELECT one.value FROM settings, json_each(settings.value) AS one
        WHERE ?1 AND settings.key = 'web-push.subscriptions' AND one.key = sessions.id)))
    FROM sessions WHERE id NOT IN (SELECT names.key FROM settings, json_each(settings.value) AS names
      WHERE settings.key = 'group:sessions')";

const WHIPS: &str = "SELECT json_array(at, thread_id, title, project_id, provider_id, model) FROM whips ORDER BY at";
/// The programs whose windows the agents of a project may see and use.
const PROGRAMS: &str =
    "SELECT json_array(project_id, json_object('path', path, 'process', process, 'addedAt', added_at))
    FROM window_allowlist ORDER BY added_at";
const TEMPLATES: &str = "SELECT data FROM workflow_templates ORDER BY rowid";
/// How long a person can go back to that Boite without losing the end of what an agent remembers.
const RETURN: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The turns that no conversation has any more, and those of the ones that stay there, as `usage::keep` leaves a turn.
fn spent(mode: Mode) -> String {
    let (usage, all, private) = (rows::used("provider"), rows::threads(mode), rows::PRIVATE);
    format!(
        "WITH left_there AS (SELECT threads.id, provider_id, model
             FROM threads WHERE id IN (SELECT id FROM ({all}) WHERE why <> '{private}')),
           spent AS (SELECT finished_at, usage, provider_id AS provider, model, iif(unsure, '{UNSURE}', NULL) AS whose
             FROM removed_turn_usage
             UNION ALL
             SELECT finished_at, usage, iif(execution IS NULL, provider_id, execution ->> 'providerId'),
               iif(execution IS NULL, model, coalesce(execution ->> 'effectiveModel', execution ->> 'model')), NULL
             FROM left_there JOIN turns ON thread_id = left_there.id WHERE finished_at IS NOT NULL)
         SELECT json_object('finishedAt', finished_at, 'usage', {usage}, 'threadId', whose,
           'execution', json_object('providerId', provider, 'model', model)) FROM spent"
    )
}

impl Old {
    /// Each thing once, before the core serves.
    pub(super) fn machine(&self) -> Result<()> {
        self.logins()?;
        let (chosen, mut held) = self.chosen()?;
        // Connected and told to the agents, as there. Its links in their profiles are of whoever goes on in its place.
        let mut folder = self.setting::<Option<Config>>("brain")?;
        if let Some(config) = folder.as_mut().filter(|_| !self.goes_on()) {
            held.extend((config.global_instructions.take() == Some(true)).then_some("brain.globalInstructions"));
            let pulls = config.auto_pull.take().filter(|pull| *pull != AutoPull::default());
            held.extend(pulls.map(|_| "brain.autoPull"));
        }
        if self.lives_on() {
            held.extend(["autoRemoveWorktrees", "mochis"]);
        }
        let links = self.setting::<Vec<brain::Ours>>("brain.links")?;
        let (last_sync, pull_error) = (self.setting("brain.lastSync")?, self.setting("brain.pullError")?);
        let switches = self.setting::<BTreeMap<String, bool>>("provider-switches")?;
        let asked = self.setting::<BTreeMap<AccountId, bool>>("quota-accounts")?;
        let unasked = asked.into_iter().filter(|(_, is_on)| !is_on).map(|(id, _)| id).collect::<Vec<_>>();
        let key = self.setting::<Option<String>>("subscription-proxy-key")?;
        let key = key.map_or(Value::Null, |text| json!({ "text": text, "revision": token::new() }));
        let linked = self.setting::<Option<String>>(linked::PROGRAM)?;
        let resets = self.setting::<BTreeMap<String, Value>>("quota-reset-attempts")?;
        let token = json!(self.setting::<Option<String>>("subscription-proxy-management-token")?);
        let devices = self.beside::<Paired>("a paired device", DEVICES, [self.mode != Mode::Trial])?;
        let paused = self.setting::<Option<Limits>>("agents:limits")?.unwrap_or(Limits { paused: false });
        let brains = self.brains()?;
        let whips = self.beside::<Crack>("a crack of the whip", WHIPS, [])?;
        let templates = self.beside::<Template>("a workflow that was kept", TEMPLATES, [])?;
        let programs = self.beside::<(ProjectId, AllowedApp)>("a program that a project allows", PROGRAMS, [])?;
        // That Boite reads what its agents wrote as they left it: until it is sure to stay away, all of it stays so.
        let packs = if self.goes_on() { RETURN } else { transcripts::DAY };
        self.app.write(|tx| {
            if is_new(tx, "settings")? {
                under(tx, settings::DOCUMENT, chosen.into())?;
                transcripts::chosen(tx, packs)?;
                under(tx, providers::SWITCHES, json!(switches))?;
                under(tx, limits::OFF, json!(unasked))?;
                under(tx, brain::KEPT, json!(folder))?;
                if self.goes_on() {
                    brain::take_over(tx, links, last_sync, pull_error)?;
                }
                under(tx, gateway::KEY, key)?;
                under(tx, gateway::TOKEN, token)?;
                under(tx, linked::PROGRAM, json!(linked))?;
                limits::reset::take_over(tx, resets)?;
                whips::take_over(tx, &whips)?;
                workflows::take_over_templates(tx, templates)?;
                windows::take_over(tx, programs)?;
                // Their folders are the same: two nights at once would write the same memory.
                let limits = if self.lives_on() { Limits { paused: true } } else { paused };
                if limits.paused {
                    mochis::set_limits(tx, limits)?;
                }
                brains.map_or(Ok(()), |root| mochis::live_in(tx, root))?;
                self.agents()?;
                self.releases();
                #[derive(Default, Deserialize)]
                struct Skips {
                    skipped: BTreeMap<String, String>,
                }
                let skips = fs::read(self.folder.join("harness-updates.json"));
                let skips = skips.map(|text| serde_json::from_slice(&text).unwrap_or_default());
                providers::updates::take_over(tx, skips.unwrap_or_else(|_| Skips::default()).skipped)?;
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

    /// Whose own login a person took out, which ones were refused, and at which share of a plan they want to hear of it.
    fn logins(&self) -> Result<()> {
        let is_said = "SELECT json_quote(substr(key, length(?1) + 1)) FROM settings
            WHERE substr(key, 1, length(?1)) = ?1 AND value = 'true'";
        let removed = self.beside("a login that was taken out", is_said, ["account-default-removed:"])?;
        let refused = self.beside("a login that was refused", is_said, ["account-auth-rejected:"])?;
        let (set, told) = (self.setting("quota-alerts")?, self.setting("quota-alerts.fired")?);
        self.app.write(|tx| {
            if !is_new(tx, "logins")? {
                return Ok(());
            }
            accounts::take_over(tx, removed, refused)?;
            // That Boite tells of it itself while it lives.
            if self.lives_on() { Ok(()) } else { limits::alerts::take_over(tx, set, told) }
        })
    }

    /// The settings that a person chose, and those of them that stay off.
    fn chosen(&self) -> Result<(Map<String, Value>, Vec<&'static str>)> {
        let mut chosen = self.setting::<Map<String, Value>>("settings")?;
        // From before that was a setting: agents did both.
        chosen.entry("agentBotCreation").or_insert(json!("free"));
        chosen.entry("coordinationReach").or_insert(json!("group"));
        let mut held = vec![];
        for name in HELD.into_iter().filter(|_| !self.goes_on()) {
            let value = chosen.remove(name).unwrap_or_default();
            held.extend((!value.is_null() && value != json!(false)).then_some(name));
        }
        // The gateway of this machine: two would spend the same logins.
        let is_here = chosen.get("subscriptionProxy").is_some_and(|proxy| proxy["mode"] == "local");
        if is_here && self.lives_on() {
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
            let Some(name) = file.file_name().and_then(OsStr::to_str) else { continue };
            // One that a person removes is set aside before it is gone for good, and that Boite may have ended between.
            let aside = name.strip_suffix(".removing");
            let name = aside.unwrap_or(name);
            let is_gone = aside.is_some() && self.kept::<bool>("provider-removed", name)?;
            if !name.ends_with(".json") || is_gone || aside.is_none() && self.goes_on() {
                continue;
            }
            fs::create_dir_all(&ours)?;
            if !ours.join(name).exists()
                && let Err(error) = fs::copy(&file, ours.join(name))
            {
                log!("import: the agent {name} stays there: {error}");
            }
        }
        Ok(())
    }

    /// What it installed of agents, which it may still run.
    fn releases(&self) {
        for agent in fs::read_dir(self.folder.join("agents")).into_iter().flatten().flatten() {
            let id = agent.file_name().to_string_lossy().into_owned();
            let there = providers::Shelf::new(&self.folder, &id);
            if let Err(error) = providers::Shelf::new(&self.app.dir, &id).take_over(&there) {
                log!("import: the release of {id} stays there: {}", error.problem().message);
            }
        }
    }

    /// Brings in what the turns used whose conversations do not come, so that a year of spending is a whole one.
    pub(super) fn spent(&self) -> Result<()> {
        if self.app.read(|view| Ok(view.document::<Option<Time>>(&mark("spent"))?.is_some()))? {
            return Ok(());
        }
        let turns = self.beside::<Box<RawValue>>("what a turn used", &spent(self.mode), [])?;
        self.app.write(|tx| {
            is_new(tx, "spent")?;
            let sql = "INSERT INTO turns (data) VALUES (?1)";
            turns.iter().try_for_each(|turn| tx.execute(sql, [turn.get()]).map(drop))
        })
    }
}

/// The keys of that Boite, for a core that goes on under its name. In its own folder this one may be `known` already, or
/// the first to need a name. One that is there and cannot be read stops the first start: the devices and the other
/// machines would never know this one again.
pub fn keys(Import { folder, mode }: Import, here: &Db, is_known: bool) -> anyhow::Result<Option<Former>> {
    if mode == Mode::Trial || mode == Mode::Next && is_known {
        return Ok(None);
    }
    let former = push_keys(folder).map_err(Error::into_anyhow).and_then(|push| Former::read(folder, push));
    match former {
        Err(error) if mode == Mode::Next && is_here(here).map_err(Error::into_anyhow)? => {
            log!("import: it keeps its own keys: {error:?}");
            Ok(None)
        }
        Ok(former) if mode == Mode::Machine => former.named().map(Some),
        former => former.map(Some),
    }
}

/// Those that push services know it by, if any device has its notifications.
fn push_keys(folder: &Path) -> Result<Option<(String, String)>> {
    let Some(db) = journal(&folder.join(JOURNAL))? else { return Ok(None) };
    let sql = "SELECT value ->> 'publicKey', value ->> 'privateKey' FROM settings WHERE key = 'web-push.keys'";
    let keys = db.query_row(sql, [], |row| Ok(row.get::<_, Option<_>>(0)?.zip(row.get(1)?))).optional()?;
    Ok(keys.flatten())
}

/// Writes a document of the old Boite under what was chosen here already.
pub(super) fn under(tx: &mut Tx, name: &str, there: Value) -> Result<()> {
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
