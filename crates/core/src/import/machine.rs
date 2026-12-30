//! What comes in of the machine: its settings, its agents, the devices it let in, what is being written for conversations
//! that do not exist yet, and what was spent in those that are gone.
//!
//! On a trial the old Boite may still run beside this one. So whatever opens this machine to others, shares something or
//! acts on what both have stays off until a person turns it on here, and the log says what that is.

use super::{
    Import, JOURNAL, Mode, Old, journal,
    marks::{is_here, is_new, mark},
    rows,
    since::Kind,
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
const HELD: [&str; 12] = [
    "listenOnLan",
    "publicUrl",
    "remoteAccess",
    "contacts",
    "groupThreads",
    "groupBots",
    "groupBuilds",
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
/// What the agent of each account listed, and that part of it alone where a gateway added more. The key is
/// `model-catalog:["claude","acc_..."]`.
const MODELS: &str = "
    SELECT json_object('accountId', substr(list.key, 15) ->> 1, 'models', list.value -> 'models',
      'probedAt', list.value -> 'probedAt', 'own', own.value -> 'models')
    FROM settings AS list LEFT JOIN settings AS own ON own.key = 'model-catalog:native:' || substr(list.key, 15)
    WHERE list.key GLOB 'model-catalog:[[]*'";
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
    /// Each thing once, and again when it changed there, before the core serves.
    pub(super) fn machine(&self) -> Result<()> {
        self.app.write(|tx| {
            self.logins(tx)?;
            let is_first = is_new(tx, "settings")?;
            self.preferences(tx, is_first)?;
            self.beside_them(tx, is_first)?;
            if is_first {
                self.agents()?;
                self.releases();
            }
            self.devices(tx)
        })?;
        let drafts = "SELECT json_quote(id) FROM composer_records WHERE section = 'drafts'";
        self.beside::<String>("a draft", drafts, [])?.iter().try_for_each(|id| self.draft("drafts", id))
    }

    /// What a person chose for the whole machine.
    fn preferences(&self, tx: &mut Tx, is_first: bool) -> Result<()> {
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
        let asked = self.setting::<BTreeMap<AccountId, bool>>("quota-accounts")?;
        let unasked = asked.into_iter().filter(|(_, is_on)| !is_on).map(|(id, _)| id).collect::<Vec<_>>();
        let key = self.setting::<Option<String>>("subscription-proxy-key")?;
        let key = key.map_or(Value::Null, |text| json!({ "text": text, "revision": token::new() }));
        let token = json!(self.setting::<Option<String>>("subscription-proxy-management-token")?);
        let linked = json!(self.setting::<Option<String>>(linked::PROGRAM)?);

        let before = settings::settings(tx)?;
        self.blend(tx, is_first, "settings", settings::DOCUMENT, chosen)?;
        let turned = self.setting::<Option<Time>>(settings::storage::TURNED)?;
        self.lay(tx, is_first, settings::storage::TURNED, settings::storage::TURNED, json!(turned))?;
        let now = settings::settings(tx)?;
        settings::storage::changed(tx, &before, &now)?;
        self.blend(tx, is_first, "provider-switches", providers::SWITCHES, self.setting("provider-switches")?)?;
        self.lay(tx, is_first, "quota-accounts", limits::OFF, json!(unasked))?;
        self.lay(tx, is_first, "brain", brain::KEPT, json!(folder))?;
        self.lay(tx, is_first, "subscription-proxy-key", gateway::KEY, key)?;
        self.lay(tx, is_first, "subscription-proxy-management-token", gateway::TOKEN, token)?;
        self.lay(tx, is_first, linked::PROGRAM, linked::PROGRAM, linked)?;
        if is_first && !held.is_empty() {
            log!("import: these settings stay off until you turn them on here: {}", held.join(", "));
        }
        Ok(())
    }

    /// What goes with them: what is kept of each, and what a person never sees in the settings.
    fn beside_them(&self, tx: &mut Tx, is_first: bool) -> Result<()> {
        let is_due = |rows: &[&str]| is_first || rows.iter().any(|row| self.since.has(Kind::Row, row));
        if is_first || self.since.ran {
            // That Boite reads what its agents wrote as they left it: until it is sure to stay away, all of it stays so.
            transcripts::chosen(tx, if self.goes_on() { RETURN } else { transcripts::DAY })?;
            whips::take_over(tx, &self.beside::<Crack>("a crack of the whip", WHIPS, [])?)?;
        }
        if self.goes_on() && is_due(&["brain.links", "brain.lastSync", "brain.pullError"]) {
            let links = self.setting::<Vec<brain::Ours>>("brain.links")?;
            brain::take_over(tx, links, self.setting("brain.lastSync")?, self.setting("brain.pullError")?)?;
        }
        if is_due(&["quota-reset-attempts"]) {
            limits::reset::take_over(tx, self.setting("quota-reset-attempts")?)?;
        }
        let mut templates = self.beside::<Template>("a workflow that was kept", TEMPLATES, [])?;
        templates.retain(|template| is_first || self.since.has(Kind::Template, &template.id));
        workflows::take_over_templates(tx, templates, self.since.of(Kind::Template, ""))?;
        let mut programs = self.beside::<(ProjectId, AllowedApp)>("a program that a project allows", PROGRAMS, [])?;
        programs.retain(|(id, app)| is_first || self.since.has(Kind::Program, format!("{id}/{}", app.path)));
        windows::take_over(tx, programs, self.since.of(Kind::Program, ""))?;

        let paused = self.setting::<Option<Limits>>("agents:limits")?.unwrap_or(Limits { paused: false });
        // Their folders are the same: two nights at once would write the same memory.
        let limits = if self.lives_on() { Limits { paused: true } } else { paused };
        if is_due(&["agents:limits"]) && (limits.paused || !is_first) {
            mochis::set_limits(tx, limits)?;
        }
        if is_due(&["agents:brain-root"]) {
            mochis::live_in(tx, self.brains()?, is_first)?;
        }
        if is_first {
            #[derive(Default, Deserialize)]
            struct Skips {
                skipped: BTreeMap<String, String>,
            }
            let skips = fs::read(self.folder.join("harness-updates.json"));
            let skips = skips.map(|text| serde_json::from_slice(&text).unwrap_or_default());
            providers::updates::take_over(tx, skips.unwrap_or_else(|_| Skips::default()).skipped)?;
            providers::models::take_over(tx, self.beside("a list of models", MODELS, [])?)?;
        }
        Ok(())
    }

    /// One that was removed here stays out, and one that was removed there goes here too.
    fn devices(&self, tx: &mut Tx) -> Result<()> {
        for device in self.beside::<Paired>("a paired device", DEVICES, [self.mode != Mode::Trial])? {
            let id = device.session.id;
            if is_new(tx, id)? {
                devices::take_over(tx, &device)?;
            } else if self.since.has(Kind::Device, id) {
                devices::follow(tx, id, Some(device))?;
            }
        }
        let gone = self.since.gone(Kind::Device).filter_map(|id| id.parse().ok());
        gone.into_iter().try_for_each(|id| devices::follow(tx, id, None))
    }

    /// Writes a document of the machine: under what was chosen here the first time, and as it is there once it changed.
    fn lay(&self, tx: &mut Tx, is_first: bool, row: &str, name: &str, there: Value) -> Result<()> {
        if is_first {
            under(tx, name, there)
        } else if !self.since.has(Kind::Row, row) {
            Ok(())
        } else if there.is_null() {
            tx.execute("DELETE FROM documents WHERE id = ?1", [name]).map(drop)
        } else {
            tx.put_document(name, &there)
        }
    }

    /// The same for one that holds many things, each by itself.
    fn blend(&self, tx: &mut Tx, is_first: bool, row: &str, name: &str, mut there: Map<String, Value>) -> Result<()> {
        if is_first {
            return under(tx, name, there.into());
        }
        let row = format!("{row}/");
        let mut here = tx.document::<Map<String, Value>>(name)?;
        for one in self.since.of(Kind::Entry, &row) {
            match there.remove(one) {
                Some(value) => here.insert(one.into(), value),
                None => here.remove(one),
            };
        }
        if self.since.of(Kind::Entry, &row).next().is_some() { tx.put_document(name, &here) } else { Ok(()) }
    }

    /// Whose own login a person took out, which ones were refused, and at which share of a plan they want to hear of it.
    fn logins(&self, tx: &mut Tx) -> Result<()> {
        let is_first = is_new(tx, "logins")?;
        let said = |start: &str| -> Result<Vec<(String, bool)>> {
            let is_so = "SELECT json_quote(substr(key, length(?1))) FROM settings WHERE key GLOB ?1 AND value = 'true'";
            let so = self.beside::<String>("what became of a login", is_so, [format!("{start}*")])?;
            let moved = self.since.of(Kind::Row, start).map(|name| (name.into(), so.iter().any(|one| one == name)));
            Ok(if is_first { so.iter().map(|name| (name.clone(), true)).collect() } else { moved.collect() })
        };
        let refused = said("account-auth-rejected:")?.into_iter();
        let refused = refused.filter_map(|(id, is_so)| Some((id.parse().ok()?, is_so)));
        accounts::take_over(tx, said("account-default-removed:")?, refused.collect())?;
        let moved: Vec<_> = self.since.of(Kind::Entry, "quota-alerts/").collect();
        // That Boite tells of it itself while it lives.
        if self.lives_on() || !is_first && moved.is_empty() {
            return Ok(());
        }
        let mut set = self.setting::<BTreeMap<String, limits::alerts::Shares>>("quota-alerts")?;
        set.retain(|account, _| is_first || moved.contains(&&**account));
        limits::alerts::take_over(tx, set, self.setting("quota-alerts.fired")?, &moved)
    }

    /// The settings that a person chose, and those of them that stay off.
    fn chosen(&self) -> Result<(Map<String, Value>, Vec<&'static str>)> {
        let mut chosen = self.setting::<Map<String, Value>>("settings")?;
        // From before that was a setting: agents did both.
        chosen.entry("agentBotCreation").or_insert(json!("free"));
        chosen.entry("coordinationReach").or_insert(json!("group"));
        // From before a whole User-Agent was refused after that of the browser: it was read as one in its place.
        let profiles = chosen.get_mut("browserProfiles").and_then(Value::as_array_mut).into_iter().flatten();
        for agent in profiles.filter_map(|profile| profile.get_mut("userAgent")) {
            let is_whole =
                agent["value"].as_str().is_some_and(|text| text.trim().to_lowercase().starts_with("mozilla/"));
            if is_whole && agent["mode"] == "suffix" {
                agent["mode"] = json!("replace");
            }
        }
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
