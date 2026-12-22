//! Settings. The journal keeps only what a person changed: the rest follows the defaults of the build.

use crate::{
    error::{Error, Result},
    router::Routes,
    store::{Db, Tx},
    threads, turns,
};
use api::settings::{Get, Set, Settings, Updated};
use serde_json::{Map, Value};

const DOCUMENT: &str = "settings";

/// What a client finds in a new installation.
const DEFAULTS: &str = r#"{
    "threadDoneRetentionDays": 3,
    "threadDeletionRetentionDays": 30,
    "worktreeStorage": { "mode": "project", "directory": null },
    "warmProcessMinutes": 0,
    "listenOnLan": false,
    "agentCpuCapPercent": 75,
    "agentMemoryBudgetPercent": 60,
    "threadMemoryCapMb": 0,
    "memoryReserveMb": 0,
    "memoryProtection": true,
    "focusGuard": true,
    "muteAgents": true,
    "reapOrphans": true,
    "autoUpdateHarnesses": false,
    "autoCompact": { "tokens": null, "moments": ["cache-expiry"] },
    "autoResumeLimitedThreads": true,
    "agentBotCreation": "ask",
    "coordinationReach": "project",
    "contacts": false
}"#;

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(|view, _| settings(view));
    routes.write::<Set>(set);
}

pub fn settings(db: &Db) -> Result<Settings> {
    resolve(db.document(DOCUMENT)?)
}

fn resolve(chosen: Map<String, Value>) -> Result<Settings> {
    let mut all: Map<String, Value> = serde_json::from_str(DEFAULTS)?;
    all.extend(chosen);
    serde_json::from_value(Value::Object(all)).map_err(|error| Error::Invalid(format!("settings: {error}")))
}

fn set(tx: &mut Tx, change: Map<String, Value>) -> Result<Settings> {
    let mut chosen: Map<String, Value> = tx.document(DOCUMENT)?;
    chosen.extend(change);
    let settings = resolve(chosen.clone())?;
    tx.put_document(DOCUMENT, &chosen)?;
    if !settings.auto_resume_limited_threads {
        turns::forget_limits(tx)?;
    }
    tx.emit(&Updated(settings.clone()));
    threads::tidy(tx)?;
    Ok(settings)
}
