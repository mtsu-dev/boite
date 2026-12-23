//! The file an agent keeps a copy in.

use super::{Made, Point, Source};
use crate::{App, accounts, error::log, outside};
use agents::claude;
use api::accounts::Account;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Puts what was said since, up to this entry if that is known, at the end of the file of the copy. No process writes in
/// either now.
pub fn join(of: &Source, from: &Point, until: Option<&str>, made: &Made) -> bool {
    let Some(file) = &made.file else { return false };
    let source = file.with_file_name(format!("{}.jsonl", of.session));
    let join = || -> io::Result<bool> {
        let (source, copy) = (fs::read_to_string(source)?, fs::read_to_string(file)?);
        if until.is_some_and(|entry| !source.contains(&format!(r#""uuid":"{entry}""#))) {
            return Ok(false);
        }
        let Some(since) = claude::since(&source, &from.entry, &copy, &made.session) else { return Ok(false) };
        OpenOptions::new().append(true).open(file)?.write_all(since.as_bytes())?;
        Ok(true)
    };
    join().unwrap_or_else(|error| {
        log!("{}: what was said since could not join it: {error}", file.display());
        false
    })
}

/// The file of the copy that its agent calls so.
pub fn of(app: &'static App, source: &Source, session: &str) -> Option<PathBuf> {
    let known = app.read(|view| {
        let account = view.get::<Account>(source.account)?;
        Ok((app.providers.get(&account.provider_id)?.protocol, accounts::home(app, &account)?))
    });
    let (protocol, home) = known.ok()?;
    let cwd = Path::new(&source.cwd);
    let real = host::real(cwd).unwrap_or_else(|_| cwd.into());
    let kept = outside::kept(protocol?, &home, Some([cwd, &real]));
    kept.into_iter().find(|kept| kept.session == session).map(|kept| kept.file)
}

pub fn remove(file: PathBuf) {
    if let Err(error) = fs::remove_file(&file) {
        log!("{}: a copy that nobody took is still there: {error}", file.display());
    }
}
