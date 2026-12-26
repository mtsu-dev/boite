//! What the Boite before this one kept of the files of its turns, for who takes such a turn back.
//!
//! It listed every file of the folder before and after each turn, and put their contents beside the lists. Here those
//! turns are one: what they changed is laid where git reads it, and the rest of both trees is what stands there now.

use super::{Checkpoint, back::By, heads::Brought};
use crate::{
    error::{Result, refuse},
    snapshot::{LARGE, Repository, Snapshot, conflict},
    token,
};
use api::{ThreadId, TurnId};
use host::task::spawn_blocking;
use serde::{Deserialize, Deserializer};
use std::{
    collections::{BTreeMap, HashMap, HashSet, btree_map::Entry},
    fs::{self, File as Opened},
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

/// No list is longer than this, in bytes.
const LONGEST: u64 = 64 << 20;
/// How a file begins that was packed.
const PACKED: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

/// The files of a folder at some moment, by name.
type Files = HashMap<String, File>;
/// Each file before the first turn that changed it, and after the last.
type Changed = BTreeMap<String, [Option<File>; 2]>;

#[derive(Clone, PartialEq, Deserialize)]
struct File {
    /// Of its content, which has this for a name.
    hash: String,
    #[serde(rename = "mode", deserialize_with = "runs")]
    is_program: bool,
    /// Where it leads.
    link: Option<String>,
    /// It was too large to have a copy.
    #[serde(default)]
    unbacked: bool,
}

/// The lists of a turn.
#[derive(Deserialize)]
struct Noted {
    root: PathBuf,
    before: Option<Files>,
    after: Option<Files>,
    /// Why nobody can take it back.
    reason: Option<String>,
    git: Option<Moves>,
}

/// What git did meanwhile.
#[derive(Deserialize)]
struct Moves {
    moved: Option<Brought>,
}

/// What some of those turns changed together.
pub struct Old {
    /// Where the contents are.
    kept: PathBuf,
    files: Changed,
    brought: Brought,
}

/// Where it kept what it knew of a conversation, in the folder of its data.
pub fn folder(data: &Path, thread: ThreadId) -> PathBuf {
    data.join("checkpoints").join(thread.to_string())
}

/// What it kept of a conversation goes, with the contents that no other conversation has.
pub fn forget(data: &Path, thread: ThreadId) -> io::Result<()> {
    let (all, kept) = (data.join("checkpoints").join("objects"), folder(data, thread));
    let contents = fs::read_dir(kept.join("objects"))?.filter_map(|file| file.ok()?.file_name().into_string().ok());
    let contents: Vec<_> = contents.collect();
    fs::remove_dir_all(kept)?;
    // It gave each of them a second name, beside those of all the others.
    for hash in contents {
        let path = all.join(hash.get(..2).unwrap_or_default()).join(hash);
        if Opened::open(&path).is_ok_and(|file| host::is_only_name(&file, &path)) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn runs<'de, D: Deserializer<'de>>(mode: D) -> Result<bool, D::Error> {
    Ok(u32::deserialize(mode)? & 0o100 != 0)
}

fn unpacked(stored: Vec<u8>, most: u64) -> io::Result<Vec<u8>> {
    if !stored.starts_with(&PACKED) {
        return Ok(stored);
    }
    let mut content = vec![];
    zstd::Decoder::new(&*stored)?.take(most).read_to_end(&mut content)?;
    Ok(content)
}

impl Old {
    /// What `turns` changed in a folder, the oldest first, or nothing when one of them has no list.
    pub async fn read(kept: PathBuf, folder: &Path, turns: &[TurnId]) -> Result<Option<Self>> {
        let (folder, turns) = (folder.to_owned(), turns.to_vec());
        spawn_blocking(move || {
            let read = |turn: &TurnId| {
                let list = unpacked(fs::read(kept.join(format!("{turn}.json"))).ok()?, LONGEST).ok()?;
                serde_json::from_slice(&list).ok()
            };
            let Some(noted) = turns.iter().map(read).collect::<Option<Vec<_>>>() else { return Ok(None) };
            let (files, brought) = together(&host::real(folder)?, noted)?;
            Ok(Some(Self { kept, files, brought }))
        })
        .await?
    }

    /// The same as one turn of ours, for who has the store to itself.
    pub async fn checkpoint(self, repository: &Repository, thread: ThreadId, turn: TurnId) -> Result<Checkpoint> {
        // From here on, what our index has is what stands there now.
        repository.snapshot().await?;
        let names: Vec<_> = self.files.keys().flat_map(|name| [name.as_bytes(), b"\0"].concat()).collect();
        let converted = repository.converted(&names).await?;
        let (mut before, mut after) = (vec![], vec![]);
        for (name, [was, is]) in self.files {
            before.push((name.clone(), was));
            after.push((name, is));
        }
        let mut before = snapshot(repository, self.kept.clone(), before, &converted).await?;
        let mut after = snapshot(repository, self.kept, after, &converted).await?;
        // The end of a turn says how the lines ended before it.
        after.endings = std::mem::take(&mut before.endings);
        let after = Some(after);
        let (root, store, brought) = (repository.root.clone(), repository.store.clone(), self.brought);
        Ok(Checkpoint { turn, thread, root, store, before, after, head: None, is_blind: false, brought, reason: None })
    }
}

/// What the turns changed, and which files git changed.
fn together(folder: &Path, turns: Vec<Noted>) -> Result<(Changed, Brought)> {
    let mut files = BTreeMap::<String, ([Option<File>; 2], By)>::new();
    for Noted { root, before, after, reason, git } in turns {
        if let Some(reason) = reason {
            refuse!("{reason}");
        }
        let (Some(before), Some(mut after)) = (before, after) else {
            refuse!({ "says": "files-unnoted" }, "Nobody noted the files the last turn ended with.")
        };
        if root != folder {
            refuse!({ "says": "files-other-folder" }, "The conversation works in another folder since these turns.");
        }
        let brought = git.and_then(|git| git.moved).unwrap_or_default();
        let mut states: Vec<_> =
            before.into_iter().map(|(name, was)| ([Some(was), after.remove(&name)], name)).collect();
        states.extend(after.into_iter().map(|(name, is)| ([None, Some(is)], name)));
        for ([was, is], name) in states {
            let path = host::path_of(name.as_bytes());
            if !path.components().all(|part| matches!(part, Component::Normal(_))) {
                refuse!("{name} is no name of a file in this folder.");
            }
            let by = By::of(&brought, &name);
            match files.entry(name) {
                Entry::Occupied(known) if known.get().0[1] != was => {
                    return Err(conflict(known.key(), "between these turns"));
                }
                _ if was == is => {}
                Entry::Vacant(new) => drop(new.insert(([was, is], by))),
                Entry::Occupied(mut known) => {
                    let ([_, last], was_by) = known.get_mut();
                    (*last, *was_by) = (is, was_by.and(by));
                }
            }
        }
    }
    files.retain(|_, ([was, is], _)| was != is);
    let by = |who| files.iter().filter(move |(_, (_, by))| *by == who).map(|(name, _)| name.clone()).collect();
    let brought = Brought { alone: by(By::Git), mixed: by(By::Both) };
    Ok((files.into_iter().map(|(name, (states, _))| (name, states)).collect(), brought))
}

/// The files that stand there now, but for some of them, which are as they were.
async fn snapshot(
    repository: &Repository,
    kept: PathBuf,
    files: Vec<(String, Option<File>)>,
    converted: &HashSet<Vec<u8>>,
) -> Result<Snapshot> {
    let has_none = |name: &str, file: &File| file.unbacked || converted.contains(name.as_bytes());
    let (without, files): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|(name, file)| file.as_ref().is_some_and(|file| has_none(name, file)));
    // One that has no copy has a mark, another one for each of its states.
    let large = without.into_iter().map(|(name, file)| {
        let (hash, is_large) = file.map(|file| (file.hash, file.unbacked)).unwrap_or_default();
        let state = hash.get(..15).and_then(|start| u64::from_str_radix(start, 16).ok()).unwrap_or_default();
        (name, (if is_large { LARGE + 1 } else { 0 }, state))
    });
    let large = large.collect();
    let (tree, endings) = repository.tree_of(move |folder| lay(&kept, folder, files)).await?;
    Ok(Snapshot { tree, large, endings })
}

/// Puts files in a folder as they were, and says which are there and which are not.
fn lay(kept: &Path, folder: &Path, files: Vec<(String, Option<File>)>) -> Result<[Vec<String>; 2]> {
    let (mut there, mut links, mut gone) = (vec![], vec![], vec![]);
    for (name, file) in files {
        let path = folder.join(host::path_of(name.as_bytes()));
        let Some(file) = file else {
            gone.push(name);
            continue;
        };
        if let Some(link) = file.link {
            links.push((path, link));
        } else {
            let Some(content) = content(kept, &file.hash) else {
                refuse!({ "says": "files-copy-damaged", "name": name }, "The copy of {name} is missing or damaged.")
            };
            fs::create_dir_all(path.parent().unwrap_or(folder))?;
            fs::write(&path, content)?;
            if file.is_program {
                host::make_program(&path)?;
            }
        }
        there.push(name);
    }
    // At the end, and those in a folder before one of its name: nothing is written where one leads.
    for (path, link) in links.into_iter().rev() {
        fs::create_dir_all(path.parent().unwrap_or(folder))?;
        host::link_file(Path::new(&link), &path)?;
    }
    Ok([there, gone])
}

/// What a file held, if that is still what its name says.
fn content(kept: &Path, hash: &str) -> Option<Vec<u8>> {
    let stored = fs::read(kept.join("objects").join(hash)).ok()?;
    if token::hash(&stored) == hash {
        return Some(stored);
    }
    unpacked(stored, LARGE + 1).ok().filter(|content| token::hash(content) == hash)
}
