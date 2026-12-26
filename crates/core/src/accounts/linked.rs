//! The account that runs the person's own command line of Antigravity rather than the server that Boite installs.
//! Boite keeps the address of the program alone: it signs in by itself, and its settings are those of the person.

use super::Account;
use crate::{
    App,
    error::{Error, Result, refuse},
    gateway,
    providers::Provider,
    store::{Db, Tx},
};
use agents::Env;
use serde_json::json;
use std::{
    env,
    path::{Path, PathBuf},
};

/// What the program is kept under, there and in the Boite before this one.
pub const PROGRAM: &str = "account:antigravity-cli";
const AGENT: &str = "antigravity";
const NAME: &str = "agy";

/// Any other account of this agent has a folder of its own.
pub fn is_it(account: &Account) -> bool {
    is_for(&account.provider_id, account.isolation_dir.as_deref())
}

pub fn is_for(provider: &str, folder: Option<&str>) -> bool {
    provider == AGENT && folder.is_none()
}

/// The program, for as long as it stays where it was found.
pub fn program(db: &Db) -> Result<Option<String>> {
    Ok(db.document::<Option<String>>(PROGRAM)?.filter(|program| Path::new(program).is_file()))
}

/// The program, or what keeps the account from it now.
pub fn needed(db: &Db, provider: &Provider) -> Result<String> {
    if gateway::of(db, provider)?.is_some() {
        refuse!({ "says": "linked-gateway" }, "Turn off the Antigravity gateway before using its CLI account.");
    }
    match program(db)? {
        Some(program) => Ok(program),
        None => refuse!({ "says": "linked-again" }, "Reconnect the Antigravity CLI account in Providers."),
    }
}

/// It would replace itself while it works, and looks for certificates as the server does.
pub fn env() -> Env {
    let trusts = host::certificates().map(|file| ("SSL_CERT_FILE".into(), Some(file)));
    trusts.into_iter().chain([("AGY_CLI_DISABLE_AUTO_UPDATE".into(), Some("true".into()))]).collect()
}

/// Finds the program that a person wants to link. Only they do: it may be signed in as somebody else than they are.
pub fn find(app: &'static App, provider: &Provider, asked: &str) -> Result<String> {
    let expected = "agy or the full path to the Antigravity CLI";
    let wrong = |why: String| Error::Wrong(why, json!({ "field": "antigravityCli", "expected": expected }));
    let path = Path::new(asked);
    let is_named =
        path.file_name().is_some_and(|name| ["agy", "agy.exe"].iter().any(|it| name.eq_ignore_ascii_case(it)));
    let is_path = path.is_absolute() && is_named && !asked.contains(['\0', '\r', '\n']);
    if provider.id != AGENT || asked != NAME && !is_path {
        return Err(wrong(format!("antigravityCli expects {expected} for Antigravity")));
    }
    app.read(|view| {
        if provider.is_on().is_err() || gateway::of(view, provider)?.is_some() {
            refuse!({ "says": "linked-off" }, "Enable Antigravity without a gateway before adding its CLI account.");
        }
        if view.rows::<Account>("", [])?.iter().any(is_it) {
            refuse!({ "says": "linked-already" }, "The Antigravity CLI account is already connected.");
        }
        Ok(())
    })?;
    let found = if asked == NAME { host::locate(NAME).or_else(installed) } else { Some(path.into()) };
    let found = found
        .filter(|path| path.is_file())
        .ok_or_else(|| wrong(format!("Boite cannot find {asked} on this machine")))?;
    Ok(found.to_string_lossy().into_owned())
}

/// Where its own installer puts it, which is not always among the programs of the shell.
fn installed() -> Option<PathBuf> {
    let local = env::var_os("LOCALAPPDATA").map(|folder| PathBuf::from(folder).join("agy/bin/agy.exe"));
    let home = env::home_dir().map(|home| home.join(".local/bin/agy"));
    local.into_iter().chain(home).find(|path| path.is_file())
}

pub fn keep(tx: &mut Tx, program: Option<&str>) -> Result<()> {
    tx.put_document(PROGRAM, &program)
}
