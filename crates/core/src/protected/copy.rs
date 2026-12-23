//! The private copy of a project that a closed room works in.
//!
//! It holds the plain files of the project and none of its secrets: no link, no file with a second name, nothing that
//! [looks like a secret](super::secret), nothing of a login. The room writes in the copy alone. What it made there
//! comes back [when it holds](super::publish).

use super::{Read, secret};
use crate::error::{Result, refuse};
use api::{Time, shared::Secret};
use host::Look;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read as _, Write},
    path::{Path, PathBuf},
};

/// How much of what was read is read again with what follows, so that a secret between two pieces is one.
const OVERLAP: usize = 1024;

/// A file as it was when it was copied.
pub struct Kept {
    pub look: Look,
    pub digest: [u8; 32],
    /// It was lent although it looks like a secret: it is read there, and never written.
    pub fixed: bool,
}

pub struct Copy {
    /// The project, by its plain path.
    pub from: PathBuf,
    /// The folder of the room, and the copy in it.
    pub scratch: PathBuf,
    pub root: PathBuf,
    /// What is never copied, wherever it is.
    secrets: Vec<PathBuf>,
    pub reads: Vec<Read>,
    pub files: BTreeMap<String, Kept>,
    /// The folders that were copied, by what tells each from another in its place.
    pub folders: BTreeMap<String, [u64; 2]>,
    /// The kind of the secret that kept all in the last time, and whether the name of the file gave it away.
    pub caught: Option<(Secret, bool)>,
}

/// The bytes of a file that was copied, or what kind of secret it says.
type Bytes = std::result::Result<([u8; 32], Look), Secret>;

impl Copy {
    /// Copies a project into a folder that is not there yet.
    pub fn make(from: &Path, scratch: &Path, secrets: Vec<PathBuf>, reads: Vec<Read>) -> Result<Self> {
        if !from.is_absolute() || plain(from).is_none_or(|real| real != from) || !from.is_dir() {
            refuse!("execution.checkout: expected an absolute canonical directory");
        }
        if secret::is_in(from, &secrets) {
            refuse!("execution.checkout: credential directories cannot contain the checkout");
        }
        host::private_folder(scratch)?;
        let scratch = scratch.canonicalize()?;
        let root = scratch.join("checkout");
        host::private_folder(&root)?;
        let (files, folders) = (BTreeMap::new(), BTreeMap::new());
        let mut copy = Self { from: from.into(), scratch, root, secrets, reads, files, folders, caught: None };
        copy.take("").and_then(|()| copy.still_lent()).inspect_err(|_| wipe(&copy.scratch))?;
        Ok(copy)
    }

    /// What nothing with this name is ever copied or brought back for.
    pub fn is_barred(&self, name: &str, path: &str) -> bool {
        name.contains(['\\', ':'])
            || name.chars().any(|sign| sign < ' ')
            || name.ends_with(['.', ' '])
            || secret::is_in(&self.from.join(path), &self.secrets)
    }

    /// Whether a folder with the name of a secret holds a file that was lent.
    pub fn leads_to_lent(&self, path: &str) -> bool {
        self.reads.iter().any(|read| read.path.strip_prefix(path).is_some_and(|rest| rest.starts_with('/')))
    }

    fn take(&mut self, path: &str) -> Result<()> {
        let folder = self.from.join(path);
        self.folders.insert(path.into(), host::look(&folder)?.id);
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else { continue };
            let own = under(path, &name);
            if self.is_barred(&name, &own) {
                continue;
            }
            let (from, to) = (entry.path(), self.root.join(&own));
            let look = host::look(&from)?;
            if look.is_folder() {
                if secret::path(&own).is_none() || self.leads_to_lent(&own) {
                    host::private_folder(&to)?;
                    self.take(&own)?;
                }
            } else if look.is_file() {
                let fixed = self.is_lent(&own, &from, &look);
                if ((secret::path(&own).is_none() && look.links == 1) || fixed)
                    && let Ok((digest, look)) = copy_file(&from, &to, fixed)?
                {
                    self.files.insert(own, Kept { look, digest, fixed });
                }
            }
        }
        Ok(())
    }

    fn is_lent(&self, path: &str, real: &Path, look: &Look) -> bool {
        let now = Time::now();
        self.reads.iter().any(|read| read.path == path && read.until > now && read.identity == identity(real, look))
    }

    /// Whatever was lent still is the same file, and for some time yet.
    pub fn still_lent(&self) -> Result<()> {
        let now = Time::now();
        for read in &self.reads {
            let real = self.from.join(&read.path);
            let is_same = || host::look(&real).is_ok_and(|look| identity(&real, &look) == read.identity);
            let is_kept = self.files.get(&read.path).is_some_and(|kept| kept.fixed);
            if !is_kept || read.until <= now || plain(&real).is_none_or(|found| found != real) || !is_same() {
                refuse!("execution.readOverrides: expected the same authorized file and live expiry");
            }
        }
        Ok(())
    }

    /// The project is where it was, and is the one it was.
    pub fn still_there(&self) -> Result<()> {
        let is_same = |look: Look| look.is_folder() && self.folders.get("") == Some(&look.id);
        if plain(&self.from).is_none_or(|real| real != self.from) || !host::look(&self.from).is_ok_and(is_same) {
            refuse!("execution.checkout: expected the captured directory identity");
        }
        Ok(())
    }

    /// The files the room may read and not write.
    pub fn fixed(&self) -> Vec<String> {
        self.files.iter().filter(|(_, kept)| kept.fixed).map(|(path, _)| path.clone()).collect()
    }
}

/// What tells a file from any other, and from itself after a change.
pub fn identity(real: &Path, look: &Look) -> String {
    let Look { id: [disk, number], size, written, changed, .. } = look;
    format!("{}|{disk}|{number}|{size}|{written}|{changed}", real.display())
}

/// A path without a link in it, as this system writes one.
pub fn plain(path: &Path) -> Option<PathBuf> {
    let real = path.canonicalize().ok()?;
    let text = real.to_string_lossy();
    // Windows puts a mark before a path it was asked to make plain.
    Some(text.strip_prefix(r"\\?\").filter(|rest| !rest.starts_with("UNC")).map_or_else(|| real.clone(), PathBuf::from))
}

pub fn under(path: &str, name: &str) -> String {
    if path.is_empty() { name.into() } else { format!("{path}/{name}") }
}

/// Copies one file and reads what it says, both from the same open file: whatever takes its place meanwhile is not
/// copied, and one that changes meanwhile is refused.
pub fn copy_file(from: &Path, to: &Path, lent: bool) -> Result<Bytes> {
    let mut source = host::open_itself(from, false)?;
    let look = host::look_at(&source)?;
    if !look.is_file() || look.links != 1 && !lent {
        refuse!("execution.file: expected a regular file without unauthorized hard links");
    }
    let mut copy = host::make_file(to, &look)?;
    let (mut digest, mut piece, mut kept) = (Sha256::new(), vec![0; OVERLAP + (64 << 10)], 0);
    let mut found = None;
    loop {
        let read = source.read(&mut piece[kept..])?;
        if read == 0 {
            break;
        }
        let end = kept + read;
        found = found.or_else(|| secret::text(&piece[..end]).filter(|_| !lent));
        digest.update(&piece[kept..end]);
        copy.write_all(&piece[kept..end])?;
        let rest = end.saturating_sub(OVERLAP);
        piece.copy_within(rest..end, 0);
        kept = end - rest;
    }
    if host::look_at(&source)? != look {
        refuse!("execution.file: source changed during capture");
    }
    if let Some(kind) = found {
        drop(copy);
        fs::remove_file(to)?;
        return Ok(Err(kind));
    }
    Ok(Ok((digest.finalize().into(), look)))
}

/// What the bytes of an open file are, from its start.
pub fn digest_of(mut file: &File) -> Result<[u8; 32]> {
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest)?;
    Ok(digest.finalize().into())
}

/// Removes the folder of a room, whatever what ran in it did to its rights. Nothing runs in it any more; some systems
/// take a moment to believe it.
pub fn wipe(scratch: &Path) {
    fn open(folder: &Path) {
        let _ = host::private_folder(folder);
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                open(&entry.path());
            }
        }
    }
    if !scratch.exists() {
        return;
    }
    open(scratch);
    for _ in 0..20 {
        match fs::remove_dir_all(scratch) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            _ => return,
        }
    }
    crate::error::log!("the folder of a closed room could not be removed");
}
