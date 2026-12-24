//! Whether an account can work, by what the files of its login say.

use super::{linked, share};
use crate::{
    error::Result,
    gateway,
    providers::{AuthKind, Provider},
    store::Db,
};
use api::accounts::AccountStatus;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::Path;

/// The first file an agent keeps its login in, from its folder.
pub fn session_file(provider: &Provider) -> Option<&str> {
    let own = provider.profile.session.as_ref().filter(|files| !files.is_empty());
    own.unwrap_or(&provider.auth.session).first().map(String::as_str)
}

/// Whether an agent can work with a login. Whoever the gateway serves needs none.
pub fn standing(db: &Db, provider: &Provider, folder: Option<&str>) -> Result<AccountStatus> {
    if linked::is_for(&provider.id, folder) {
        return Ok(if linked::program(db)?.is_some() { AccountStatus::Ok } else { AccountStatus::Error });
    }
    Ok(match gateway::of(db, provider)? {
        Some(_) => AccountStatus::Ok,
        None if gateway::is_needed(provider) => AccountStatus::Unauthenticated,
        None => status(provider, folder),
    })
}

/// What the files of a login say of it.
pub fn status(provider: &Provider, folder: Option<&str>) -> AccountStatus {
    let auth = &provider.auth;
    let own = provider.profile.session.as_ref();
    let files = own.filter(|files| !files.is_empty()).unwrap_or(&auth.session);
    if auth.kind == AuthKind::None {
        return AccountStatus::Ok;
    }
    if files.is_empty() && auth.sqlite.is_none() {
        return AccountStatus::Unknown;
    }
    let homes = folder.map_or_else(|| share::homes(provider), |folder| vec![folder.into()]);
    let mut is_read = true;
    let signed_in = homes.iter().any(|home| {
        let base = auth.sqlite.as_ref().map_or(Some(false), |base| has_rows(&home.join(&base.file), &base.tables));
        is_read &= base.is_some();
        !files.is_empty() && files.iter().all(|file| home.join(file).exists()) || base == Some(true)
    });
    match signed_in {
        true => AccountStatus::Ok,
        // It works without, or it keeps the login somewhere else, or where nobody can read it now.
        false if auth.optional || own.is_some_and(Vec::is_empty) || !is_read => AccountStatus::Unknown,
        // It has one in each folder it works in.
        false if homes.iter().any(|home| home.is_relative()) => AccountStatus::Unknown,
        false => AccountStatus::Unauthenticated,
    }
}

/// Whether a database that an agent keeps its logins in has one. `None` for one that is locked, or is no database.
fn has_rows(file: &Path, tables: &[String]) -> Option<bool> {
    if !file.exists() {
        return Some(false);
    }
    let base = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    for table in tables {
        // An agent may add a table, or drop one, between two of its versions.
        let is_there = base.table_exists(None, table.as_str()).ok()?;
        let read = |sql: String| base.query_row(&sql, [], |_| Ok(())).optional();
        if is_there && read(format!("SELECT 1 FROM \"{table}\" LIMIT 1")).ok()?.is_some() {
            return Some(true);
        }
    }
    Some(false)
}
