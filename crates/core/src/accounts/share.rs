//! What an account of its own has from the person's folder: their settings, instructions, skills, servers.
//!
//! Folders are links, so a skill added later is there as well. Files are copies, for an agent that writes one would
//! write the person's: they are taken again when they differ. A [mark](mark) says which ones came from here. What the
//! account had of its own in the same place is kept beside it, under another name.

mod mark;

use crate::{
    disk::write_whole,
    error::{Result, log},
    providers::{AuthKind, Provider},
};
use api::hooks::Missed;
use mark::Mark;
use std::{
    env,
    path::{Path, PathBuf, is_separator},
};
use url::Url;

/// What the variables begin with that move a folder of all programs.
const SHARED: &str = "XDG_";
/// The variable that says where pi keeps what it knows.
pub const PI: &str = "PI_CODING_AGENT_DIR";

/// Where an agent keeps what a variable moves, for someone who never set that variable. The first that exists.
const HOMES: [(&str, &str); 14] = [
    ("CLAUDE_CONFIG_DIR", ".claude"),
    ("CODEX_HOME", ".codex"),
    ("DSH_AGENTS_HOME", ".agents"),
    ("DSH_HOME", ".dsh"),
    ("GEMINI_HOME", ".gemini"),
    ("GROK_HOME", ".grok"),
    ("HERMES_HOME", "AppData/Local/hermes"),
    ("HERMES_HOME", ".hermes"),
    (PI, ".pi/agent"),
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

/// The person's own folder that a variable of the agent stands for. A relative one follows the folder it works in.
pub fn home(provider: &Provider, variable: &str) -> Option<PathBuf> {
    let set = set(provider, None, variable).filter(|set| !set.is_empty());
    set.map(|set| named(variable, set)).or_else(|| usual(variable))
}

/// What it stands for in an account of its own, whose folder is `folder`.
pub fn own(provider: &Provider, folder: &Path, variable: &str) -> Option<PathBuf> {
    let place = provider.profile.isolation.get(variable)?;
    Some(place.replace("{isolationDir}", &folder.to_string_lossy()).into())
}

/// The folder that a variable stands for on this machine.
pub fn usual(variable: &str) -> Option<PathBuf> {
    if let Some(set) = env::var(variable).ok().filter(|set| !set.is_empty()) {
        return Some(named(variable, set));
    }
    let home = env::home_dir()?;
    let known: Vec<_> =
        HOMES.iter().filter(|(name, _)| *name == variable).map(|(_, inside)| under(&home, inside)).collect();
    known.iter().find(|folder| folder.exists()).or(known.last()).cloned()
}

/// The folder that a variable is set to, as its agent reads it.
fn named(variable: &str, set: String) -> PathBuf {
    if variable == PI { read_by_pi(&set) } else { set.into() }
}

/// Pi takes a home written as `~`, the address of a file, and on Windows a drive as a shell writes it, which mean nothing
/// to the system.
pub fn read_by_pi(folder: &str) -> PathBuf {
    let drive = folder.strip_prefix("/mnt/").or(folder.strip_prefix("/cygdrive/")).or(folder.strip_prefix('/'));
    if let Some(drive) = drive.filter(|_| cfg!(windows) && !folder.contains('\\')) {
        let (letter, inside) = drive.split_once('/').unwrap_or((drive, ""));
        if letter.len() == 1 && letter.as_bytes()[0].is_ascii_alphabetic() {
            return format!("{letter}:/{inside}").into();
        }
    }
    let inside = folder.strip_prefix('~').filter(|inside| inside.is_empty() || inside.starts_with(is_separator));
    if let Some((inside, home)) = inside.zip(env::home_dir()) {
        return home.join(inside.trim_start_matches(is_separator));
    }
    let address = folder.starts_with("file://").then(|| Url::parse(folder).ok()?.to_file_path().ok()).flatten();
    address.unwrap_or_else(|| folder.into())
}

/// Where the logins of an agent are, for the person's own account.
pub struct Logins {
    /// The folder that its login is looked for in.
    pub home: PathBuf,
    /// All in these is the agent's.
    pub folders: Vec<PathBuf>,
    /// The files that hold the login, wherever they are.
    pub files: Vec<PathBuf>,
}

pub fn logins(provider: &Provider) -> Logins {
    let person = env::home_dir().unwrap_or_default();
    // A root with something unknown in it, such as the folder of an account, is no place yet.
    let roots = provider.roots.iter().filter_map(|root| provider.places.fill(root)).map(PathBuf::from);
    let mut folders: Vec<_> = roots.filter(|root| root.is_absolute()).collect();
    let mut variables = provider.profile.isolation.keys();
    let first = variables.clone().find_map(|variable| Some((variable, home(provider, variable)?)));
    let is_shared = first.as_ref().is_some_and(|(variable, _)| variable.starts_with(SHARED));
    let home_of_it = first.map_or_else(|| person.join(format!(".{}", provider.id)), |(_, home)| home);
    if provider.auth.kind == AuthKind::None {
        return Logins { home: home_of_it, folders, files: vec![] };
    }
    // Every program has its folder in one that a variable of the desktop moves: only that of the agent is a login.
    let moved = variables.by_ref().filter_map(|variable| {
        let to = home(provider, variable)?;
        if !variable.starts_with(SHARED) {
            return Some(vec![to]);
        }
        let (_, inside) = HOMES.iter().find(|(name, _)| name == variable)?;
        let usual = under(&person, inside);
        let own = folders.iter().filter_map(|root| root.strip_prefix(&usual).ok()).filter(|own| *own != Path::new(""));
        Some(own.map(|own| to.join(own)).collect())
    });
    let moved: Vec<_> = moved.flatten().collect();
    folders.extend(moved);
    if !is_shared {
        folders.push(home_of_it.clone());
    }
    let own = provider.profile.session.as_ref().filter(|files| !files.is_empty());
    let mut files: Vec<_> = own.unwrap_or(&provider.auth.session).iter().map(|file| home_of_it.join(file)).collect();
    if let Some(base) = &provider.auth.sqlite {
        let base = home_of_it.join(&base.file);
        let base = [host::real(&base).ok(), Some(base)].into_iter().flatten();
        files.extend(base.flat_map(|base| {
            ["", "-wal", "-shm", "-journal"].map(|end| {
                let mut file = base.clone().into_os_string();
                file.push(end);
                PathBuf::from(file)
            })
        }));
    }
    Logins { home: home_of_it, folders, files }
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_folder_of_pi_is_where_pi_reads_it() {
        let home = env::home_dir().unwrap();
        for (written, read) in [
            ("~/external", home.join("external")),
            ("~", home.clone()),
            ("file:///srv/pi", "/srv/pi".into()),
            ("file:///srv/my%20pi", "/srv/my pi".into()),
            ("file://localhost/srv/pi", "/srv/pi".into()),
            ("/srv/pi", "/srv/pi".into()),
            ("/c/pi", "/c/pi".into()),
            ("~other/pi", "~other/pi".into()),
            // It follows the folder that pi starts in.
            ("relative/agent", "relative/agent".into()),
        ] {
            assert_eq!(read_by_pi(written), read);
        }
    }
}
