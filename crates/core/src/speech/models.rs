//! The models that are on this machine, in the folder of the Boite before this one: those of the [catalogue], and those
//! somebody added from a link, each with a small file that says where it came from.

use super::catalogue::{CATALOGUE, Entry, Runtime, can_run, entry};
use crate::{disk::write_whole, order, token};
use api::speech::{Backend, Kind, Model};
use hyper::Uri;
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use std::{
    env::consts::{ARCH, OS},
    fs, io,
    path::{Path, PathBuf},
};

/// What is ours in the folder beside the models of the catalogue: this Boite's, and those of the one before it.
const FOLDERS: [&str; 8] = [
    "custom",
    "runtime",
    "runtime-sherpa",
    "runtime-whistle",
    "runtime-staging",
    "native-staging",
    ".bench",
    ".unpacked",
];
const LEFTOVERS: [&str; 4] = [".part", ".part.json", ".tgz", ".zip"];

/// The folder of one data folder's models.
pub struct Shelf(pub PathBuf);

/// A model that somebody added.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Added {
    pub id: String,
    pub url: String,
    pub name: String,
    pub host: String,
    /// Zero until its server has said it.
    #[serde(default)]
    pub bytes: u64,
}

impl Added {
    /// What a link leads to, or why it is no link for this.
    pub fn from(link: &str) -> Result<Self, &'static str> {
        const WANTED: &str = "speech.url must be an https:// link to a ggml Whisper model, without a user name or \
                              password, at most 2048 characters";
        let address = link.split('#').next().unwrap_or_default();
        let is_short = link.len() <= 2048 && !link.contains(char::is_whitespace);
        let uri = address.parse::<Uri>().ok().filter(|uri| is_short && uri.scheme_str() == Some("https"));
        let uri = uri.filter(|uri| uri.authority().is_some_and(|whole| !whole.as_str().contains('@'))).ok_or(WANTED)?;
        let host = uri.host().filter(|host| !host.is_empty()).ok_or(WANTED)?.to_string();
        let digest = token::hash(link);
        Ok(Self {
            id: format!("custom-{}", &digest[..12]),
            url: address.into(),
            name: name(uri.path(), &host),
            host,
            bytes: 0,
        })
    }
}

/// The last word of an address, as far as it is safe to show.
fn name(path: &str, host: &str) -> String {
    let last = path.rsplit('/').find(|word| !word.is_empty()).unwrap_or_default();
    let last = percent_decode_str(last).decode_utf8_lossy();
    let is_plain = |letter: &char| letter.is_ascii_alphanumeric() || "_.-() ".contains(*letter);
    let name: String = last.chars().filter(is_plain).collect::<String>().trim().chars().take(80).collect();
    if name.is_empty() { host.into() } else { name }
}

pub fn is_added(id: &str) -> bool {
    let digest = id.strip_prefix("custom-").unwrap_or_default();
    digest.len() == 12 && digest.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

impl Shelf {
    /// The files of a model, the one it is known by first. None for a name that is no model's.
    pub fn files(&self, id: &str) -> Vec<PathBuf> {
        match entry(id) {
            Some(entry) => entry.paths().map(|path| self.0.join(path)).collect(),
            None if is_added(id) => vec![self.0.join("custom").join(format!("{id}.bin"))],
            None => vec![],
        }
    }

    pub fn has(&self, id: &str) -> bool {
        let files = self.files(id);
        !files.is_empty() && files.iter().all(|file| file.is_file())
    }

    pub fn runtime(&self, runtime: &Runtime) -> PathBuf {
        self.0.join(runtime.folder)
    }

    /// Whether all that runs the models of a kind is there.
    pub fn runs(&self, backend: Option<Backend>) -> bool {
        let has = |runtime: Runtime| {
            let folder = self.runtime(&runtime);
            runtime.files().all(|file| folder.join(file).is_file())
        };
        Runtime::of(backend, OS, ARCH).map_or_else(|| can_run(backend, OS, ARCH), has)
    }

    fn note(&self, id: &str) -> PathBuf {
        self.0.join("custom").join(format!("{id}.json"))
    }

    pub fn added(&self, id: &str) -> Option<Added> {
        let added: Added = serde_json::from_slice(&fs::read(self.note(id)).ok()?).ok()?;
        (is_added(id) && added.id == id).then_some(added)
    }

    pub fn keep(&self, added: &Added) -> anyhow::Result<()> {
        Ok(write_whole(&self.note(&added.id), serde_json::to_vec(added)?)?)
    }

    pub fn all(&self) -> Vec<Model> {
        let mut all: Vec<_> = CATALOGUE.iter().map(|entry| self.offered(entry)).collect();
        let notes = fs::read_dir(self.0.join("custom")).into_iter().flatten().flatten();
        let mut added: Vec<_> =
            notes.filter_map(|note| self.added(note.file_name().to_str()?.strip_suffix(".json")?)).collect();
        order::by_key(&mut added, |added| added.name.to_lowercase());
        all.extend(added.into_iter().map(|added| Model {
            kind: Kind::Custom,
            installed: self.has(&added.id),
            id: added.id,
            name: added.name,
            bytes: added.bytes,
            host: Some(added.host),
            tier: None,
            backend: None,
            streaming: None,
            legacy: None,
        }));
        all
    }

    fn offered(&self, entry: &Entry) -> Model {
        Model {
            id: entry.id.into(),
            kind: Kind::Catalogue,
            name: entry.name.into(),
            bytes: entry.bytes(),
            tier: Some(entry.tier),
            host: None,
            installed: self.has(entry.id),
            backend: entry.backend,
            streaming: (entry.backend == Some(Backend::Nemotron)).then_some(true),
            legacy: entry.is_old.then_some(true),
        }
    }

    /// Takes a model away, with what there is of one that never came whole.
    pub fn remove(&self, id: &str) -> io::Result<()> {
        if let Some(entry) = entry(id).filter(|entry| !entry.folder.is_empty()) {
            return gone(&self.0.join(entry.folder));
        }
        for file in self.files(id) {
            // A folder in the place of a file is somebody else's.
            for path in [part(&file), file.with_added_extension("part.json"), file] {
                if !path.is_dir() {
                    gone(&path)?;
                }
            }
        }
        if is_added(id) { gone(&self.note(id)) } else { Ok(()) }
    }

    /// Takes away every model and what runs them, with what unfinished downloads left. A file that somebody put here by
    /// hand stays: a setting may name it.
    pub fn clear(&self) -> io::Result<()> {
        for entry in &CATALOGUE {
            self.remove(entry.id)?;
        }
        for folder in FOLDERS {
            gone(&self.0.join(folder))?;
        }
        for file in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            let name = file.file_name();
            if LEFTOVERS.iter().any(|end| name.to_string_lossy().ends_with(end)) {
                gone(&file.path())?;
            }
        }
        Ok(())
    }
}

/// Where a file is until it is whole. The Boite before this one had it there too, and it is gone on with.
pub fn part(file: &Path) -> PathBuf {
    file.with_added_extension("part")
}

/// Deletes a file or a folder that may not be there.
pub fn gone(path: &Path) -> io::Result<()> {
    let done = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    done.or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_named_after_its_file_and_known_by_its_digest() {
        let added = Added::from("https://models.example/a/ggml%20tiny%3Cb%3E.bin?download=true").expect("a link");
        assert_eq!((&*added.name, &*added.host), ("ggml tinyb.bin", "models.example"));
        assert!(is_added(&added.id) && !is_added("custom-../../secret"));
        assert_eq!(Added::from("https://models.example/").expect("a link").name, "models.example");
        for link in ["http://models.example/a.bin", "https://me:key@models.example/a.bin", "https://", "a.bin", ""] {
            assert!(Added::from(link).is_err(), "{link}");
        }
    }
}
