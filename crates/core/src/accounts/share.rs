//! What an account of its own has from the person's folder: their settings, instructions, skills, servers.
//!
//! Folders are links, so a skill added later is there as well. Files are copies, for an agent that writes one would
//! write the person's: they are taken again when they differ. A [mark](mark) says which ones came from here. What the
//! account had of its own in the same place is kept beside it, under another name.

mod mark;

use crate::{
    disk::write_whole,
    error::{Result, log},
    providers::Provider,
};
use api::hooks::Missed;
use mark::Mark;
use std::{
    env,
    path::{Path, PathBuf},
};

/// Where an agent keeps what a variable moves, for someone who never set that variable. The first that exists.
const HOMES: [(&str, &str); 13] = [
    ("CLAUDE_CONFIG_DIR", ".claude"),
    ("CODEX_HOME", ".codex"),
    ("DSH_HOME", ".dsh"),
    ("GEMINI_HOME", ".gemini"),
    ("GROK_HOME", ".grok"),
    ("HERMES_HOME", "AppData/Local/hermes"),
    ("HERMES_HOME", ".hermes"),
    ("PI_CODING_AGENT_DIR", ".pi/agent"),
    ("VIBE_HOME", ".vibe"),
    ("XDG_CACHE_HOME", ".cache"),
    ("XDG_CONFIG_HOME", ".config"),
    ("XDG_DATA_HOME", ".local/share"),
    ("XDG_STATE_HOME", ".local/state"),
];

/// The person's own folders that the variables of an agent stand for.
pub fn homes(provider: &Provider) -> Vec<PathBuf> {
    let known: Vec<_> = provider.profile.isolation.keys().filter_map(|variable| home(provider, variable)).collect();
    if !known.is_empty() {
        return known;
    }
    env::home_dir().map(|home| home.join(format!(".{}", provider.id))).into_iter().collect()
}

/// The person's own folder that a variable of the agent stands for.
pub fn home(provider: &Provider, variable: &str) -> Option<PathBuf> {
    set(provider, None, variable).filter(|set| !set.is_empty()).map(Into::into).or_else(|| usual(variable))
}

/// What it stands for in an account of its own, whose folder is `folder`.
pub fn own(provider: &Provider, folder: &Path, variable: &str) -> Option<PathBuf> {
    let place = provider.profile.isolation.get(variable)?;
    Some(place.replace("{isolationDir}", &folder.to_string_lossy()).into())
}

/// The folder that a variable stands for on this machine.
pub fn usual(variable: &str) -> Option<PathBuf> {
    if let Some(set) = env::var(variable).ok().filter(|set| !set.is_empty()) {
        return Some(set.into());
    }
    let home = env::home_dir()?;
    let known: Vec<_> =
        HOMES.iter().filter(|(name, _)| *name == variable).map(|(_, inside)| under(&home, inside)).collect();
    known.iter().find(|folder| folder.exists()).or(known.last()).cloned()
}

/// A folder in another, as the system writes it: its path is looked for in files, and given to agents.
fn under(folder: &Path, inside: &str) -> PathBuf {
    inside.split('/').fold(folder.into(), |folder: PathBuf, name| folder.join(name))
}

/// What a variable is set to for the agent.
fn set(provider: &Provider, folder: Option<&str>, variable: &str) -> Option<String> {
    provider.env(folder).into_iter().rev().find(|(name, _)| name == variable)?.1
}

/// Brings the folder of an account up to date with the person's, and tells what it could not have.
pub fn prepare(provider: &Provider, folder: &Path) -> Vec<Missed> {
    let missed = |path: &str, message: String| Missed { path: path.into(), message };
    if let Err(error) = seed(provider, folder) {
        return vec![missed("", error.problem().message)];
    }
    let before = Mark::read(folder);
    let (mut mark, mut problems) = (before.clone(), vec![]);
    for shared in &provider.shared {
        let Some(to) = own(provider, folder, &shared.variable) else { continue };
        let from = home(provider, &shared.variable);
        for path in &shared.paths {
            let taken = match &from {
                Some(from) if *from == to => Ok(()),
                Some(from) => {
                    let moved = shared.retarget.get(path).into_iter().flatten();
                    let moved: Vec<_> = moved.map(|name| (from.join(name), to.join(name))).collect();
                    mark.take(folder, &from.join(path), &to.join(path), &moved)
                }
                None => Err(unknown(&shared.variable)),
            };
            problems.extend(taken.err().map(|why| missed(path, why)));
        }
    }
    for shared in &provider.shared_keys {
        let Some(to) = own(provider, folder, &shared.variable) else { continue };
        let moved = env::var_os(&shared.variable).is_some_and(|set| !set.is_empty());
        let beside = shared.home.as_ref().and_then(|path| Some(env::home_dir()?.join(path.strip_prefix("~/")?)));
        let from = beside.filter(|_| !moved).or_else(|| Some(home(provider, &shared.variable)?.join(&shared.path)));
        let to = to.join(&shared.path);
        let taken = match from {
            Some(from) if from == to => Ok(()),
            Some(from) => mark.take_keys(folder, &from, &to, &shared.keys),
            None => Err(unknown(&shared.variable)),
        };
        problems.extend(taken.err().map(|why| missed(&shared.path, why)));
    }
    if mark != before
        && let Err(error) = mark.write(folder)
    {
        log!("{}: {error:?}", folder.display());
    }
    problems
}

fn unknown(variable: &str) -> String {
    format!("Boite does not know where {variable} points when it is not set")
}

/// What an agent finds in a new folder, and changes as it wants from then on.
fn seed(provider: &Provider, folder: &Path) -> Result<()> {
    host::private_folder(folder)?;
    for (path, text) in &provider.seed_files {
        let path = folder.join(path);
        if !path.exists() {
            write_whole(&path, text)?;
        }
    }
    Ok(())
}
