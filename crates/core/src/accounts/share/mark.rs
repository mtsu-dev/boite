//! What came from the person's folder into that of an account, and what each piece was when it came: so what the
//! account wrote itself is never taken for a copy.

use crate::{
    disk::{write_like, write_private, write_whole},
    error::Result,
    token,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs::{self, Metadata},
    io::{self, ErrorKind},
    path::{Component, Path, PathBuf},
};

const FILE: &str = ".boite-shared.json";

/// Every place is written from the folder of the account, with `/`.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    links: BTreeSet<String>,
    /// The hash of what was written there.
    files: BTreeMap<String, String>,
    /// The hash of a value, by `<file>#<key>`.
    keys: BTreeMap<String, String>,
}

/// Or a sentence on why the account does not have it.
type Taken = Result<(), String>;

impl Mark {
    pub fn read(folder: &Path) -> Self {
        fs::read(folder.join(FILE)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    pub fn write(&self, folder: &Path) -> Result<()> {
        Ok(write_whole(&folder.join(FILE), serde_json::to_string_pretty(self)?)?)
    }

    /// `moved` are the paths that a copy names and that are elsewhere for it.
    pub fn take(&mut self, folder: &Path, from: &Path, to: &Path, moved: &[(PathBuf, PathBuf)]) -> Taken {
        let place = place(folder, to)?;
        let taken = match look(from, true).map_err(said)? {
            None => self.leave(to, &place),
            Some(found) if found.is_dir() => self.link(from, to, place),
            Some(_) => self.copy(from, to, place, moved),
        };
        taken.map_err(said)
    }

    /// The person has it no more. It goes, if it is still what came from them.
    fn leave(&mut self, to: &Path, place: &str) -> io::Result<()> {
        match look(to, false)? {
            Some(now) if now.is_symlink() && self.links.contains(place) => unlink(to)?,
            Some(now) if now.is_file() && self.files.get(place) == Some(&hash(fs::read(to)?)) => fs::remove_file(to)?,
            _ => {}
        }
        self.links.remove(place);
        self.files.remove(place);
        Ok(())
    }

    fn link(&mut self, from: &Path, to: &Path, place: String) -> io::Result<()> {
        if let Some(now) = look(to, false)? {
            let is_link = now.is_symlink();
            if !is_link || fs::canonicalize(to).ok() != fs::canonicalize(from).ok() {
                self.clear(to, &place, is_link)?;
            }
        }
        if look(to, false)?.is_none() {
            fs::create_dir_all(to.parent().unwrap_or(to))?;
            host::link_folder(from, to)?;
        }
        self.files.remove(&place);
        self.links.insert(place);
        Ok(())
    }

    fn copy(&mut self, from: &Path, to: &Path, place: String, moved: &[(PathBuf, PathBuf)]) -> io::Result<()> {
        let mut text = fs::read(from)?;
        if !moved.is_empty() {
            text = retarget(String::from_utf8_lossy(&text).into_owned(), moved).into();
        }
        let wanted = hash(&text);
        let same = match look(to, false)? {
            Some(now) if now.is_file() => {
                let same = hash(fs::read(to)?) == wanted;
                // An agent may write its settings at every start: a copy is taken again, whoever changed it.
                if !same && !self.files.contains_key(&place) {
                    set_aside(to)?;
                }
                same
            }
            // Never written through.
            Some(now) => self.clear(to, &place, now.is_symlink()).map(|()| false)?,
            None => false,
        };
        if !same {
            write_whole(to, text)?;
        }
        self.links.remove(&place);
        self.files.insert(place, wanted);
        Ok(())
    }

    /// Makes room for what is the person's.
    fn clear(&self, to: &Path, place: &str, is_link: bool) -> io::Result<()> {
        if is_link && self.links.contains(place) { unlink(to) } else { set_aside(to) }
    }

    /// Takes some keys of a JSON file whose others are the account's own.
    pub fn take_keys(&mut self, folder: &Path, from: &Path, to: &Path, keys: &[String]) -> Taken {
        let place = place(folder, to)?;
        let there = look(to, false).map_err(said)?;
        if there.as_ref().is_some_and(Metadata::is_symlink) {
            return Err(through(to, to));
        }
        let theirs = look(from, true).map_err(said)?.map_or_else(|| Ok(Map::new()), |_| object(from))?;
        let mut ours = there.map_or_else(|| Ok(Map::new()), |_| object(to))?;
        // Kept only once the file has them: the agent may write the same value itself later.
        let (mut known, mut own, mut is_new) = (self.keys.clone(), Map::new(), false);
        for key in keys {
            let id = format!("{place}#{key}");
            let now = ours.get(key).map(|value| hash(value.to_string()));
            let Some(wanted) = theirs.get(key) else {
                if let Some(came) = known.remove(&id)
                    && now == Some(came)
                {
                    ours.remove(key);
                    is_new = true;
                }
                continue;
            };
            let came = hash(wanted.to_string());
            if now.as_ref() != Some(&came) {
                is_new = true;
                if let Some(had) = ours.insert(key.clone(), wanted.clone())
                    && !known.contains_key(&id)
                {
                    own.insert(key.clone(), had);
                }
            }
            known.insert(id, came);
        }
        let text = |map: &Map<String, Value>| serde_json::to_string_pretty(map).map_err(|error| error.to_string());
        // A server's variables may be secrets.
        if !own.is_empty() {
            write_private(&aside(to), text(&own)?.as_bytes()).map_err(said)?;
        }
        if is_new {
            write_like(to, text(&ours)?.as_bytes()).map_err(said)?;
        }
        self.keys = known;
        Ok(())
    }
}

/// Where something is in the folder of an account. What goes through a link would be written outside.
fn place(folder: &Path, to: &Path) -> Result<String, String> {
    let inside = to.strip_prefix(folder).unwrap_or(Path::new(""));
    let mut names = vec![];
    for part in inside.components() {
        let Component::Normal(name) = part else { return Err(outside(to)) };
        names.push(name.to_string_lossy());
    }
    if names.is_empty() {
        return Err(outside(to));
    }
    let above = inside.ancestors().skip(1).map(|part| folder.join(part)).filter(|above| above != folder);
    let links: Vec<_> = above.filter(|above| above.is_symlink()).collect();
    links.last().map_or_else(|| Ok(names.join("/")), |link| Err(through(link, to)))
}

fn outside(to: &Path) -> String {
    format!("{} is outside the account directory", to.display())
}

fn through(link: &Path, to: &Path) -> String {
    format!("{} is a link, so {} would be written outside the account directory", link.display(), to.display())
}

fn said(error: io::Error) -> String {
    error.to_string()
}

/// What is at a path. There is nothing under a file.
fn look(path: &Path, follow: bool) -> io::Result<Option<Metadata>> {
    match if follow { fs::metadata(path) } else { fs::symlink_metadata(path) } {
        Ok(found) => Ok(Some(found)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(error) => Err(error),
    }
}

/// A link to a folder is a file on one system, and an empty folder on another.
fn unlink(to: &Path) -> io::Result<()> {
    fs::remove_file(to).or_else(|_| fs::remove_dir(to))
}

fn set_aside(to: &Path) -> io::Result<()> {
    fs::rename(to, aside(to))
}

fn aside(to: &Path) -> PathBuf {
    let mut name = to.file_name().map(OsString::from).unwrap_or_default();
    name.push(format!(".own-{}", Timestamp::now().to_string().replace([':', '.'], "-")));
    to.with_file_name(name)
}

fn hash(text: impl AsRef<[u8]>) -> String {
    token::hex(Sha256::digest(text))
}

fn object(path: &Path) -> Result<Map<String, Value>, String> {
    let text = fs::read(path).map_err(said)?;
    match serde_json::from_slice(&text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(format!("{} does not hold a JSON object", path.display())),
        Err(error) => Err(format!("{} is not valid JSON: {error}", path.display())),
    }
}

/// A text with some paths replaced: as a quoted text writes them, plainly, and with `/`.
fn retarget(text: String, moved: &[(PathBuf, PathBuf)]) -> String {
    moved.iter().fold(text, |text, (from, to)| {
        let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
        let text = text.replace(&*from.replace('\\', "\\\\"), &to.replace('\\', "\\\\")).replace(&*from, &to);
        text.replace(&*from.replace('\\', "/"), &to.replace('\\', "/"))
    })
}
