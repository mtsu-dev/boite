//! What an account of its own has from the person's folder: their settings, instructions, skills, servers.
//!
//! Folders are links, so a skill added later is there as well. Files are copies, for an agent that writes one would
//! write the person's: they are taken again when the person's changed. A mark says which ones came from here, and
//! nothing else is ever replaced or removed.

use crate::{
    disk::write_whole,
    error::Result,
    providers::{AuthKind, Provider},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MARK: &str = ".boite-shared.json";
/// What the variables begin with that move a folder of all programs.
const SHARED: &str = "XDG_";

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

/// The length and the date of a file.
type Stamp = (u64, u128);

/// What came from the person's folder, by where it is now.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Ours {
    links: BTreeSet<PathBuf>,
    copies: BTreeMap<PathBuf, Stamp>,
    keys: BTreeMap<PathBuf, (Stamp, BTreeSet<String>)>,
}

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

/// The folder that a variable stands for on this machine.
pub fn usual(variable: &str) -> Option<PathBuf> {
    if let Some(set) = env::var(variable).ok().filter(|set| !set.is_empty()) {
        return Some(set.into());
    }
    let home = env::home_dir()?;
    let known: Vec<_> =
        HOMES.iter().filter(|(name, _)| *name == variable).map(|(_, inside)| home.join(inside)).collect();
    known.iter().find(|folder| folder.exists()).or(known.last()).cloned()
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
        let usual = person.join(inside);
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
        let base = [base.canonicalize().ok(), Some(base)].into_iter().flatten();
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

/// What a variable is set to for the agent.
fn set(provider: &Provider, folder: Option<&str>, variable: &str) -> Option<String> {
    provider.env(folder).into_iter().rev().find(|(name, _)| name == variable)?.1
}

/// Brings the folder of an account up to date with the person's.
pub fn prepare(provider: &Provider, folder: &Path) -> Result<()> {
    host::private_folder(folder)?;
    for (path, text) in &provider.seed_files {
        let path = folder.join(path);
        if !path.exists() {
            write_whole(&path, text)?;
        }
    }
    let mark = folder.join(MARK);
    let before = Ours::read(&mark);
    let mut ours = before.clone();
    let own = |variable: &str| set(provider, Some(&folder.to_string_lossy()), variable).map(PathBuf::from);
    for shared in &provider.shared {
        let (Some(from), Some(to)) = (home(provider, &shared.variable), own(&shared.variable)) else { continue };
        for path in &shared.paths {
            let moved = shared.retarget.get(path).into_iter().flatten().map(|name| (from.join(name), to.join(name)));
            ours.take(&from.join(path), to.join(path), &moved.collect::<Vec<_>>())?;
        }
    }
    for shared in &provider.shared_keys {
        let Some(to) = own(&shared.variable) else { continue };
        let moved = env::var_os(&shared.variable).is_some();
        let beside = shared.home.as_ref().and_then(|path| Some(env::home_dir()?.join(path.strip_prefix("~/")?)));
        let from = beside.filter(|_| !moved).or_else(|| Some(home(provider, &shared.variable)?.join(&shared.path)));
        if let Some(from) = from {
            ours.take_keys(&from, to.join(&shared.path), &shared.keys)?;
        }
    }
    if ours != before {
        write_whole(&mark, serde_json::to_string(&ours)?)?;
    }
    Ok(())
}

/// What the person has and an account does not get, because it has its own there.
pub fn missed(provider: &Provider, folder: &Path) -> Vec<String> {
    let ours = Ours::read(&folder.join(MARK));
    let mut missed = vec![];
    for shared in &provider.shared {
        let to = set(provider, Some(&folder.to_string_lossy()), &shared.variable).map(PathBuf::from);
        let (Some(from), Some(to)) = (home(provider, &shared.variable), to) else { continue };
        missed.extend(
            shared.paths.iter().filter(|path| from.join(path).exists() && ours.leaves(&to.join(path))).cloned(),
        );
    }
    missed
}

impl Ours {
    fn read(mark: &Path) -> Self {
        fs::read(mark).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    /// Whether something is there that did not come from the person's folder.
    fn leaves(&self, to: &Path) -> bool {
        fs::symlink_metadata(to).is_ok()
            && !self.copies.contains_key(to)
            && !self.links.iter().any(|link| to.starts_with(link))
    }

    /// `moved` are the paths that a copy names and that are elsewhere for it.
    fn take(&mut self, from: &Path, to: PathBuf, moved: &[(PathBuf, PathBuf)]) -> Result<()> {
        let there = fs::symlink_metadata(&to).is_ok();
        let known = self.links.contains(&to) || self.copies.contains_key(&to);
        // The account has its own, or is inside a folder that is the person's already.
        if there && !known || self.links.iter().any(|link| to != *link && to.starts_with(link)) {
            return Ok(());
        }
        let about = fs::metadata(from).ok();
        let stamp = about.as_ref().map(stamp);
        let is_folder = about.is_some_and(|about| about.is_dir());
        let same = if is_folder {
            there && fs::canonicalize(&to).ok() == fs::canonicalize(from).ok()
        } else {
            there == stamp.is_some() && self.copies.get(&to) == stamp.as_ref()
        };
        if same {
            return Ok(());
        }
        if there {
            // A link to a folder is a file on one system, and an empty folder on another.
            fs::remove_file(&to).or_else(|_| fs::remove_dir(&to))?;
        }
        self.links.remove(&to);
        self.copies.remove(&to);
        let Some(stamp) = stamp else { return Ok(()) };
        if is_folder {
            fs::create_dir_all(to.parent().unwrap_or(&to))?;
            host::link_folder(from, &to)?;
            self.links.insert(to);
        } else {
            let mut text = fs::read(from)?;
            if !moved.is_empty() {
                text = retarget(String::from_utf8_lossy(&text).into_owned(), moved).into();
            }
            write_whole(&to, text)?;
            self.copies.insert(to, stamp);
        }
        Ok(())
    }

    /// Takes some keys of a JSON file whose others are the account's own.
    fn take_keys(&mut self, from: &Path, to: PathBuf, keys: &[String]) -> Result<()> {
        let stamp = fs::metadata(from).map_or((0, 0), |about| stamp(&about));
        let (seen, ours) = self.keys.get(&to).cloned().unwrap_or_default();
        if seen == stamp {
            return Ok(());
        }
        let read = |path: &Path| -> Option<Map<String, Value>> { serde_json::from_slice(&fs::read(path).ok()?).ok() };
        let source = read(from).unwrap_or_default();
        // One that is there and makes no sense to us is not ours to write.
        let Some(mut target) = (if to.exists() { read(&to) } else { Some(Map::new()) }) else { return Ok(()) };
        let mut taken = BTreeSet::new();
        for key in keys {
            if let Some(value) = source.get(key) {
                target.insert(key.clone(), value.clone());
                taken.insert(key.clone());
            } else if ours.contains(key) {
                target.remove(key);
            }
        }
        if !taken.is_empty() || !ours.is_empty() {
            write_whole(&to, serde_json::to_string_pretty(&target)?)?;
        }
        self.keys.insert(to, (stamp, taken));
        Ok(())
    }
}

/// A text with some paths replaced, written plainly or as a quoted text writes them.
fn retarget(text: String, moved: &[(PathBuf, PathBuf)]) -> String {
    moved.iter().fold(text, |text, (from, to)| {
        let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
        text.replace(&*from.replace('\\', "\\\\"), &to.replace('\\', "\\\\")).replace(&*from, &to)
    })
}

fn stamp(about: &fs::Metadata) -> Stamp {
    let date = about.modified().ok().and_then(|date| date.duration_since(UNIX_EPOCH).ok());
    (about.len(), date.unwrap_or_default().as_nanos())
}
