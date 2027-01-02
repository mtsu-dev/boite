//! Settings. The journal keeps only what a person chose: the rest follows [the values](Settings) of the build.

pub mod apps;
pub mod asked;
mod check;
pub mod experiments;
pub mod storage;
pub mod there;

use crate::{
    App, bounds, browser, contacts, desktop,
    error::{Error, Result, log, refuse},
    gateway, guide,
    logs::story,
    mobiles, plugins,
    policy::{self, Rules},
    providers::updates,
    router::Routes,
    store::{Db, Tx},
    threads, transcripts, turns,
};
use agents::Protocol;
use api::{
    policy::Rule,
    rules::SyncKey,
    settings::{
        CompactionPolicy, Follow, FollowParams, Get, Instruct, InstructParams, ModelFavorite, ModelFavorites,
        ProxyMode, Set, Settings, Updated,
    },
    threads::Thread,
};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, path::Path, time::Duration};

pub const DOCUMENT: &str = "settings";

/// What an older version had, and an older client still sends.
const RETIRED: [&str; 6] =
    ["maxConcurrentTurns", "perAccountConcurrency", "goalTracker", "autoGoals", "autoGoalMinChars", "shortAnswers"];

/// What the machines of one owner have in common, unless one keeps its own (`syncOverrides`).
const FOLLOWED: [&str; 11] = [
    storage::NAME,
    "focusGuard",
    "muteAgents",
    "reapOrphans",
    "asyncQuestions",
    "toolSummaries",
    "autoCompact",
    "compactionByType",
    "compactionSummary",
    "cacheKeepalive",
    "autoInstallUpdates",
];

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(|view, _| settings(view));
    routes.write::<Set>(set);
    routes.write::<Follow>(|tx, FollowParams { mut patch }| {
        let own = settings(tx)?.sync_overrides;
        patch.retain(|name, _| FOLLOWED.contains(&&**name) && !own.0.contains(&SyncKey(name.clone())));
        if patch.is_empty() { settings(tx) } else { set(tx, patch) }
    });
    routes.write::<Instruct>(|tx, InstructParams { id, text }| {
        if !guide::names().any(|name| name == id) {
            return Err(Error::Wrong(
                format!("boiteInstructions.{id} must be {}", check::a_block()),
                json!({ "field": "id" }),
            ));
        }
        let mut blocks = settings(tx)?.boite_instructions.unwrap_or_default();
        blocks.remove(&id);
        blocks.extend(text.map(|text| (id, text)));
        set(tx, Map::from_iter([("boiteInstructions".into(), json!(blocks))]))
    });
    asked::routes(routes);
    experiments::routes(routes);
}

/// The settings in force.
pub fn settings(db: &Db) -> Result<Settings> {
    under(db, &policy::read())
}

/// The rules for a conversation that is full: those of its kind, or else those of all.
pub fn compaction(settings: &Settings, thread: &Thread) -> CompactionPolicy {
    let by_type = &settings.compaction_by_type;
    let own = match (thread.parent_thread_id, thread.agent_session_id) {
        (Some(_), _) => &by_type.subagent,
        (None, Some(_)) => &by_type.bot,
        (None, None) => &by_type.agent,
    };
    let mut rules = own.clone().unwrap_or_else(|| CompactionPolicy {
        auto_compact: settings.auto_compact.clone(),
        background_compaction: settings.background_compaction,
        compaction_summary: settings.compaction_summary.clone(),
    });
    rules.compaction_summary = rules.compaction_summary.filter(|focus| !focus.trim().is_empty());
    rules
}

/// How many tokens they let a conversation hold.
pub fn limit(rules: &CompactionPolicy) -> Option<u64> {
    rules.auto_compact.as_ref()?.tokens.as_ref().map(|tokens| tokens.0.into())
}

/// The settings in force with these rules.
fn under(db: &Db, rules: &Rules) -> Result<Settings> {
    in_force(db.document(DOCUMENT)?, rules)
}

/// Whether this build has a use for a setting. One of a newer Boite is kept for it.
fn is_here(name: &str) -> bool {
    experiments::runs(name) && !RETIRED.contains(&name)
}

/// Says once what the journal has that this version does not read.
pub fn start(app: &'static App) -> Result<()> {
    let chosen = app.read(|view| view.document(DOCUMENT))?;
    let tell = &mut |wrong: &check::Wrong, _| log!("settings: {}; it waits for a version that reads it", wrong.message);
    sift(chosen, &policy::read(), tell).map(drop)
}

/// What a person chose, with these rules. A value that this version refuses waits in the journal for one that takes it.
fn in_force(chosen: Map<String, Value>, rules: &Rules) -> Result<Settings> {
    sift(chosen, rules, &mut |_, _| {})
}

/// The same, which tells what it leaves out: an item of a list, or a whole setting.
fn sift(
    mut chosen: Map<String, Value>,
    rules: &Rules,
    left: &mut dyn FnMut(&check::Wrong, Option<Value>),
) -> Result<Settings> {
    chosen.retain(|name, _| is_here(name));
    for (name, _, value) in rules.decided(&chosen) {
        chosen.insert(name.into(), value);
    }
    let mut cleans = true;
    loop {
        match check::read(&chosen) {
            Ok(mut settings) => {
                if !cleans {
                    settings.storage_cleanup = storage::no_cleanup();
                }
                storage::settle(&mut settings, chosen.contains_key(storage::NAME));
                return Ok(settings);
            }
            Err(wrong) => {
                let name = wrong.setting();
                let list = chosen.get_mut(name).and_then(Value::as_array_mut);
                if let Some((item, list)) = wrong.item().zip(list) {
                    // The others count: a program that no agent may see stays hidden.
                    left(&wrong, Some(list.remove(item)));
                } else if chosen.remove(name).is_some() {
                    left(&wrong, None);
                } else {
                    return Err(Error::Internal(anyhow::anyhow!("settings: {}", wrong.message)));
                }
                cleans &= name != storage::CLEANUP;
            }
        }
    }
}

/// A client marks the setting.
fn refused(wrong: check::Wrong) -> Error {
    let field = json!({ "field": wrong.setting() });
    Error::Wrong(wrong.message, field)
}

/// Which of two lists of favorites stays: the greater.
fn rank(list: &ModelFavorites) -> Result<(u64, String)> {
    let named = |one: &ModelFavorite| {
        (one.provider_id.clone(), one.model.id.clone(), one.model.name.clone(), one.account.clone())
    };
    Ok((list.at, serde_json::to_string(&list.items.0.iter().map(named).collect::<Vec<_>>())?))
}

pub fn set(tx: &mut Tx, mut change: Map<String, Value>) -> Result<Settings> {
    if let Some((name, _)) = change.iter().find(|(name, value)| !experiments::runs(name) && **value == json!(true)) {
        refuse!("{name} is an experiment, which this build of Boite does not have.");
    }
    // A client gives back what it was told, which here says nothing of what the person chose.
    change.retain(|name, _| is_here(name));
    let mut wanted = check::read(&change).map_err(refused)?;
    if let Some(name) = wanted.more.keys().next() {
        let why = format!("{name} is not a setting this core knows");
        return Err(Error::Wrong(why, json!({ "field": name })));
    }
    if let Some(folder) = check::folder(&wanted)
        && !Path::new(folder).is_absolute()
    {
        refuse!(
            { "says": "setting-folder", "folder": folder },
            "{folder} is not the path of a folder on this machine."
        );
    }
    if let Some(titles) = &wanted.title_model {
        let id = &titles.provider_id.0;
        let writes =
            tx.app.providers.get(id).is_ok_and(|provider| provider.protocol.is_some_and(Protocol::answers_bare));
        if !writes {
            let data = json!({ "field": "titleModel", "expected": "a provider whose summary has titles: true" });
            let why = format!("titleModel names {id}, which is not a loaded provider that writes titles");
            return Err(Error::Wrong(why, data));
        }
    }
    if let Some(proxy) = wanted.subscription_proxy.as_mut().filter(|proxy| proxy.mode == Some(ProxyMode::Local)) {
        *proxy = gateway::local::here(proxy.enabled, plugins::douane_port(tx)?)?;
        change.insert("subscriptionProxy".into(), json!(proxy));
        gateway::local::prepare(tx);
    }
    tx.then(|app| app.panel_apps.ring());
    let before = settings(tx)?;
    let is_choice = change.contains_key(storage::NAME);
    let says_whom = change.contains_key("syncOverrides");
    let is_given_back = says_whom && storage::is_own(&before) && !storage::is_own(&wanted);
    // Two machines may change the list at once: the later one stays, and of two of the same time the same everywhere.
    if rank(&wanted.model_favorites)? < rank(&before.model_favorites)? {
        change.remove("modelFavorites");
    }
    let mut chosen: Map<String, Value> = tx.document(DOCUMENT)?;
    if is_choice {
        // An older program that has this journal again keeps them as long.
        wanted.transcript_storage = before.transcript_storage.clone();
        storage::settle(&mut wanted, true);
        change.extend(storage::OLDER.map(|name| (name.into(), Value::Null)));
        if !says_whom && !before.sync_overrides.0.is_empty() {
            // It may be found in the older settings alone that this machine keeps its own.
            wanted.sync_overrides = before.sync_overrides.clone();
            change.insert("syncOverrides".into(), Value::Null);
        }
    } else if chosen.contains_key(storage::NAME) {
        change.retain(|name, _| !storage::OLDER.contains(&&**name));
    }
    let Value::Object(mut wanted) = api::to_value(&wanted)? else { unreachable!("settings are an object") };
    let rules = policy::read();
    for (name, rule, value) in rules.decided(&wanted) {
        let is_on = |value: &Value| *value == true || value["enabled"] == true;
        // What a client gives back of it is not what the person chose.
        if change.remove(name).is_some_and(|asked| is_on(&asked) != is_on(&value)) {
            return Err(match (&value, rule) {
                (Value::Bool(is_on), _) => rules.refusal_about(rule, &format!("{name} stays {is_on}")),
                (_, Rule::Gateway) => rules.refusal(rule),
                (gateway, _) => rules.refusal_about(rule, gateway["baseUrl"].as_str().unwrap_or_default()),
            });
        }
    }
    let mut unread = HashMap::<_, Vec<_>>::new();
    sift(chosen.clone(), &Rules::default(), &mut |wrong, item| {
        unread.entry(wrong.setting().to_string()).or_default().extend(item);
    })?;
    for name in change.into_iter().map(|(name, _)| name) {
        match wanted.remove(&name) {
            Some(mut value) => {
                // Who writes the list was not told of these.
                if let (Value::Array(list), Some(unread)) = (&mut value, unread.remove(&name)) {
                    check::beside(&name, list, &unread).map_err(refused)?;
                    list.extend(unread);
                }
                chosen.insert(name, value)
            }
            None => chosen.remove(&name),
        };
    }
    if is_given_back && !chosen.contains_key(storage::NAME) {
        // What was found for it becomes its choice, or it would be found again and never follow another machine.
        let found = in_force(chosen.clone(), &rules)?.conversation_storage;
        chosen.insert(storage::NAME.into(), json!(found));
    }
    tx.put_document(DOCUMENT, &chosen)?;
    let settings = under(tx, &rules)?;
    follow(tx, &before, &settings)?;
    if is_choice {
        storage::chosen(tx)?;
    }
    Ok(settings)
}

/// The administrator decided something else.
pub fn ruled(tx: &mut Tx, before: &Rules, now: &Rules) -> Result<()> {
    let (before, now) = (under(tx, before)?, under(tx, now)?);
    if api::to_value(&before)? == api::to_value(&now)? { Ok(()) } else { follow(tx, &before, &now) }
}

/// Tells the clients, and does what follows from it.
fn follow(tx: &mut Tx, before: &Settings, settings: &Settings) -> Result<()> {
    storage::changed(tx, before, settings)?;
    if !settings.auto_resume_limited_threads {
        turns::forget_limits(tx)?;
    }
    if settings.subscription_proxy != before.subscription_proxy {
        gateway::changed(tx, before.subscription_proxy.as_ref(), settings.subscription_proxy.as_ref())?;
    }
    if settings.auto_update_harnesses != before.auto_update_harnesses {
        updates::chosen(tx);
    }
    tx.emit(&Updated(settings.clone()));
    let wanted = settings.clone();
    tx.then(move |app| {
        app.reach.asked.notify_one();
        bounds::chosen(app, &wanted);
    });
    if let (Value::Object(before), Value::Object(now)) = (api::to_value(before)?, api::to_value(settings)?) {
        tx.then(move |_| story::settings_changed(&before, &now));
    }
    if settings.contacts != before.contacts {
        contacts::catch_up(tx)?;
        tx.then(contacts::switched);
    }
    if !settings.device_stream {
        tx.then(mobiles::stop_films);
    }
    if !settings.codex_computer_use {
        tx.then(desktop::computer::end_all);
    }
    if !settings.dexter_pointer {
        tx.then(desktop::pointer::stop_all);
    }
    asked::changed(tx)?;
    there::changed(tx, before, settings)?;
    if json!(settings.browser_profiles) != json!(before.browser_profiles) {
        browser::settled(tx);
    }
    let kept = |settings: &Settings| json!([settings.transcript_storage, settings.thread_deletion_retention_days]);
    let is_kept_alike = kept(settings) == kept(before);
    if !is_kept_alike || settings.thread_done_retention_days != before.thread_done_retention_days {
        threads::hasten(tx)?;
    }
    if is_kept_alike { Ok(()) } else { transcripts::chosen(tx, Duration::ZERO) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{
        rules::Whole,
        settings::{KeepWhen, StorageCleanup},
    };

    /// A newer Boite may have written it, and what reads stays.
    #[test]
    fn an_item_that_does_not_read_costs_no_other() {
        let read = |mut chosen: Value| {
            chosen["focusGuard"] = json!(false);
            let Value::Object(chosen) = chosen else { unreachable!("it has a name") };
            let settings = in_force(chosen, &Rules::default()).unwrap();
            assert!(!settings.focus_guard, "the other settings stay");
            settings
        };
        let settings = read(json!({
            "windowCaptureExclusions": [1, "a", { "ofTomorrow": true }, "b"],
            "browserProfiles": [
                { "id": "p-1", "name": "One", "engine": "of-tomorrow" },
                { "id": "p-2", "name": "Two" },
                { "id": "p-3", "name": "Three", "userAgent": { "mode": "of-tomorrow", "value": "x" } },
            ],
            "browserDefaultProfile": "p-1",
        }));
        assert_eq!(json!(settings.window_capture_exclusions), json!(["a", "b"]));
        let ids: Vec<_> = settings.browser_profiles.0.iter().map(|profile| &*profile.id.0).collect();
        assert_eq!((ids, &*settings.browser_default_profile.0), (vec!["p-2"], "default"));
        let settings = read(json!({ "modelFavorites": { "at": 1, "items": [1] } }));
        assert_eq!(settings.model_favorites.items.0.len(), 0);
    }

    /// A newer Boite may have written it: what this one does by itself could delete what the person chose to keep.
    #[test]
    fn a_choice_of_what_to_clean_that_does_not_read_cleans_nothing() {
        let cleanup = |mut chosen: Value| {
            chosen["focusGuard"] = json!(false);
            let Value::Object(chosen) = chosen else { unreachable!("it has a name") };
            let settings = in_force(chosen, &Rules::default()).unwrap();
            assert!(!settings.focus_guard, "the other settings stay");
            settings.storage_cleanup
        };
        let usual = StorageCleanup::default();
        let chosen = StorageCleanup { worktree_idle_days: Whole(3), ..usual.clone() };
        let nothing = StorageCleanup {
            worktree_keep_when: KeepWhen::AnyLocalFiles,
            worktree_idle_days: Whole(0),
            ..usual.clone()
        };
        assert_eq!(cleanup(json!({ "warmProcessMinutes": "long" })), usual, "nobody chose");
        assert_eq!(cleanup(json!({ "storageCleanup": chosen, "warmProcessMinutes": "long" })), chosen);
        for unread in [
            json!({ "worktreeIdleDays": 0, "ofTomorrow": true }),
            json!({ "worktreeIdleDays": 3651, "scratchFolders": ["/scratch"] }),
            json!({ "worktreeKeepWhen": "of-tomorrow", "scratchFolders": ["/scratch"] }),
            json!({ "scratchFolders": ["/scratch", 1] }),
            json!("never"),
        ] {
            let kept = json!({ "storageCleanup": unread, "warmProcessMinutes": "long" });
            assert_eq!(cleanup(kept), nothing, "{unread}");
        }
    }
}
