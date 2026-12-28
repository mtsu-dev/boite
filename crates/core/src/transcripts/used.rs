//! Whether somebody has use for a session that no conversation names, asked just before its files go.

use super::{Seen, named};
use crate::{App, accounts, error::Result};
use api::accounts::Account;
use serde_json::Value;
use std::{fs, path::Path};

/// Somebody wrote to it since it was `Seen`, a program has a file of it open, a conversation names it by now, or a Claude
/// Code waits in it.
pub fn is_used(app: &'static App, session: &str, files: &[Seen]) -> Result<bool> {
    let is_same = |file: &Seen| Seen::of(&file.path).as_ref() == Some(file);
    if !files.iter().all(|file| is_same(file) && !host::is_open(&file.path)) {
        return Ok(true);
    }
    let (named, accounts) =
        app.read(|view| Ok((named(view, "session = ?1", [session])?, view.rows::<Account>("true", [])?)))?;
    let mut homes = accounts.iter().filter_map(|account| accounts::home(app, account).ok());
    Ok(!named.is_empty() || homes.any(|home| is_in(&home, session)))
}

/// Claude Code opens the file of a session only to write a line, and says in another one which session each program is
/// in. One that a crash left there only keeps the files of its session.
fn is_in(home: &Path, session: &str) -> bool {
    let mut programs = fs::read_dir(home.join("sessions")).into_iter().flatten().flatten();
    programs.any(|program| {
        let said = program.path().extension().is_some_and(|kind| kind == "json").then(|| fs::read(program.path()));
        let said = said.and_then(|said| serde_json::from_slice::<Value>(&said.ok()?).ok());
        said.is_some_and(|said| said["sessionId"] == session)
    })
}
