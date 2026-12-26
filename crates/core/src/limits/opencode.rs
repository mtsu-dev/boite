//! What OpenCode says of a Go subscription, for the key that either of its programs keeps.

use super::{
    page::{self, window},
    variable,
};
use crate::{
    App,
    error::{Result, refuse},
};
use api::{
    Time,
    accounts::{Account, Limits},
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const NAME: &str = "OpenCode Go";
const SERVICE: &str = "opencode-go";
const PAGE: &str = "https://opencode.ai/zen/go/v1/usage";
const WINDOWS: [(&str, &str); 3] = [("rolling", "5 hours"), ("weekly", "Weekly"), ("monthly", "Monthly")];

/// `is_new` is for the second OpenCode, which keeps its keys in its database.
pub async fn ask(app: &'static App, account: &Account, is_new: bool) -> Result<Limits> {
    let root = match variable(app, account, "XDG_DATA_HOME")? {
        Some(root) => PathBuf::from(root),
        None => env::home_dir().unwrap_or_default().join(".local/share"),
    };
    // An account with a folder of its own borrows no key from this machine.
    let given = env::var("OPENCODE_API_KEY").ok().filter(|key| !key.is_empty() && account.isolation_dir.is_none());
    let key = match given {
        Some(key) => Some(key),
        None if is_new => stored(&root.join("opencode/opencode.db")),
        None => written(&root.join("opencode/auth.json"))?,
    };
    let Some(key) = key else {
        let command = if is_new { "opencode2 auth login --standalone" } else { "opencode auth login" };
        refuse!(
            { "says": "limits-command", "name": NAME, "command": command },
            "Connect OpenCode Go with {command}, then refresh."
        );
    };
    let Some(said) = page::read(NAME, PAGE, &key, None).await? else { return page::expired(NAME) };
    let windows = WINDOWS.into_iter().filter_map(|(id, label)| {
        let seen = &said["usage"][id];
        let late = seen["resetInSec"].as_f64().filter(|seconds| *seconds >= 0.0);
        let reset = match late {
            Some(seconds) => json!(Time::now().0 + (seconds * 1000.0) as i64),
            None if seen["resetAt"].is_null() => seen["resetsAt"].clone(),
            None => seen["resetAt"].clone(),
        };
        Some(window(id, label, seen["percent"].as_f64()?, &reset))
    });
    Ok(Limits { windows: windows.collect(), ..Limits::default() })
}

fn written(file: &Path) -> Result<Option<String>> {
    let Some(logins) = fs::read(file).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok()) else {
        refuse!(
            { "says": "limits-signed-out", "name": NAME },
            "{NAME} login could not be read. Connect the account in Providers."
        );
    };
    let login = &logins[SERVICE];
    Ok(login["key"].as_str().filter(|key| login["type"] == "api" && !key.is_empty()).map(String::from))
}

fn stored(file: &Path) -> Option<String> {
    let base = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let sql =
        "SELECT value FROM credential WHERE integration_id = ?1 AND active = 1 ORDER BY time_updated DESC LIMIT 1";
    let login: String = base.query_row(sql, [SERVICE], |row| row.get(0)).ok()?;
    let login: Value = serde_json::from_str(&login).ok()?;
    login["key"].as_str().filter(|key| login["type"] == "key" && !key.is_empty()).map(String::from)
}
