//! What a file says an account takes from the person's own folder. A login, or a file each account starts with, is
//! never part of it: every account would be the same one.

use super::field::{Checked, Field, climbs, is_rooted};

/// The systems a file describes, with what it says of each.
pub type Systems<'a> = [(&'a str, Field<'a>)];

/// A path under `within`: relative, and with nothing but names in it.
pub fn inside<'a>(path: &Field<'a>, within: &str) -> Checked<String> {
    let text = path.text()?;
    plain(path, text, within)
}

fn plain(field: &Field, path: &str, within: &str) -> Checked<String> {
    let name = &field.name;
    if is_rooted(path) {
        return field.wrong(format!("a relative path inside {within}"), format!("{name} must be relative: {path}"));
    }
    if climbs(path) || path.split(['/', '\\']).any(|part| part == "." || part.is_empty()) {
        return field.wrong(
            "a path with no \"..\", \".\" or empty segment",
            format!("{name} is not a plain path under {within}: {path}"),
        );
    }
    Ok(path.replace('\\', "/"))
}

/// Where each system that sets a variable points it, below the folder of the account. `None` when none sets it.
fn folders(systems: &Systems, variable: &str) -> Option<Vec<String>> {
    let set: Vec<_> = systems.iter().filter_map(|(_, system)| system.at("isolation").given(variable)).collect();
    let below = |field: &Field| {
        let rest = field.text().ok()?.strip_prefix("{isolationDir}")?.replace('\\', "/");
        Some(rest.trim_matches('/').to_string())
    };
    (!set.is_empty()).then(|| set.iter().filter_map(below).collect())
}

/// The variable a share is found by: every system that sets it has it in the folder of the account.
fn variable<'a>(entry: &Field<'a>, systems: &Systems) -> Checked<(&'a str, Vec<String>)> {
    let field = entry.at("variable");
    let (name, variable) = (field.name.clone(), field.text()?);
    let Some(folders) = folders(systems, variable) else {
        return field.wrong(
            "an isolation variable of one of the profiles",
            format!("{name} names {variable}, which no profile isolates"),
        );
    };
    for (system, profile) in systems {
        let Some(set) = profile.at("isolation").given(variable) else { continue };
        let set = set.text()?;
        if !set.starts_with("{isolationDir}") {
            return field.wrong(
                "a variable every profile sets under {isolationDir}",
                format!(
                    "{name} names {variable}, which the {system} profile sets to {set}, outside the account directory"
                ),
            );
        }
    }
    Ok((variable, folders))
}

/// A path to share, refused when it is, holds or is in something of `guarded`.
fn path(field: &Field, variable: &str, folders: &[String], guarded: &[String]) -> Checked<String> {
    let path = inside(field, variable)?;
    let hits = |other: &&String| {
        folders.iter().any(|folder| {
            let whole = if folder.is_empty() { path.clone() } else { format!("{folder}/{path}") };
            overlap(&whole.to_lowercase(), &other.to_lowercase())
        })
    };
    match guarded.iter().find(hits) {
        Some(hit) => field.wrong(
            "a path apart from every login and seed file",
            format!("{} ({path}) overlaps {hit}, which each account keeps to itself", field.name),
        ),
        None => Ok(path),
    }
}

fn overlap(one: &str, other: &str) -> bool {
    let is_in = |inner: &str, outer: &str| inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('/'));
    one == other || is_in(one, other) || is_in(other, one)
}

pub fn check_shared(shared: &Field, systems: &Systems, guarded: &[String]) -> Checked {
    for entry in shared.list()? {
        entry.holds(&["variable", "paths", "retarget"])?;
        let (variable, folders) = variable(&entry, systems)?;
        let listed = entry.at("paths");
        let paths: Vec<String> =
            listed.list()?.iter().map(|one| path(one, variable, &folders, guarded)).collect::<Checked<_>>()?;
        if paths.is_empty() {
            return listed.wrong("at least one path", format!("{} must list at least one path", listed.name));
        }
        let Some(retarget) = entry.given("retarget") else { continue };
        let check = |field: &Field, path: &str| {
            if paths.iter().any(|known| known == path) {
                return Ok(());
            }
            field.wrong(
                format!("one of: {}", paths.join(", ")),
                format!("{} is not one of the shared paths", field.name),
            )
        };
        for (name, others) in retarget.fields()? {
            check(&others, name)?;
            others.list()?.iter().try_for_each(|other| check(other, other.text()?))?;
        }
    }
    Ok(())
}

pub fn check_keys(shared: &Field, systems: &Systems, guarded: &[String]) -> Checked {
    for entry in shared.list()? {
        entry.holds(&["variable", "path", "home", "keys"])?;
        let (variable, folders) = variable(&entry, systems)?;
        path(&entry.at("path"), variable, &folders, guarded)?;
        let keys = entry.at("keys");
        if keys.texts()?.is_empty() {
            return keys.wrong("at least one key", format!("{} must list at least one key", keys.name));
        }
        // A client in JavaScript would take it for something else than a key.
        if let Some(key) = keys.list()?.iter().find(|key| key.text().is_ok_and(|key| key == "__proto__")) {
            return key.wrong("a key other than __proto__", format!("{} cannot be __proto__", key.name));
        }
        if let Some(home) = entry.given("home") {
            in_home(&home, "must start with ~/")?;
        }
    }
    Ok(())
}

fn in_home(field: &Field, otherwise: &str) -> Checked {
    let path = field.text()?;
    match path.strip_prefix("~/") {
        Some(rest) => plain(field, rest, "the home directory").map(drop),
        None => field.wrong("a path starting with ~/", format!("{} {otherwise}: {path}", field.name)),
    }
}

/// Files an agent reads, for each a variable and a path below it, or a path below the home. `more` is what else is said
/// of each.
pub fn check_sources(sources: &Field, systems: &Systems, more: &[&str]) -> Checked {
    for entry in sources.list()? {
        entry.holds(&[&["variable", "path"], more].concat())?;
        if more.contains(&"format") {
            entry.at("format").word("hook source format", &["events", "modules"])?;
        }
        let Some(variable) = entry.given("variable") else {
            in_home(&entry.at("path"), "needs a variable or a path under ~/")?;
            continue;
        };
        let named = variable.text()?;
        if folders(systems, named).is_none() {
            return variable.wrong(
                "an isolation variable of one of the profiles",
                format!("{} names {named}, which no profile isolates", variable.name),
            );
        }
        inside(&entry.at("path"), named)?;
    }
    Ok(())
}
