//! What a closed room made, on its way into the project.
//!
//! All of it is looked at before the first byte is written: one file that must not leave the room keeps everything
//! in. What the project changed by itself since the copy is never written over.

use super::{
    copy::{Copy, Kept, copy_file, digest_of, plain, under, wipe},
    secret,
};
use crate::error::{Result, refuse};
use host::Look;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Seek},
    path::{Component, Path},
};

const NOT_PUBLISHABLE: &str = "execution.result: secret, linked or special project output is not publishable";

/// A file that leaves the room: what it says, and what it is there.
type Made = BTreeMap<String, ([u8; 32], Look)>;

impl Copy {
    /// Brings what changed in the room into the project. Gives the paths.
    pub fn publish(&mut self) -> Result<Vec<String>> {
        self.still_there()?;
        self.still_lent()?;
        let aside = self.scratch.join("publish");
        host::private_folder(&aside)?;
        let done = self.bring(&aside);
        wipe(&aside);
        done
    }

    fn bring(&mut self, aside: &Path) -> Result<Vec<String>> {
        let mut made = Made::new();
        self.caught = None;
        self.look_through("", aside, &mut made)?;
        let is_new = |(path, (digest, _)): &(&String, &([u8; 32], Look))| {
            self.files.get(*path).is_none_or(|kept| kept.digest != *digest)
        };
        let written: Vec<String> = made.iter().filter(is_new).map(|(path, _)| path.clone()).collect();
        let removed: Vec<String> = self.files.keys().filter(|path| !made.contains_key(*path)).cloned().collect();
        self.is_untouched(&made)?;
        for path in made.keys() {
            self.can_be_written(path)?;
        }
        self.still_there()?;
        self.still_lent()?;
        for path in &written {
            self.write(path, &aside.join(path), &made[path].1)?;
        }
        for path in &removed {
            let real = self.from.join(path);
            if host::look(&real)? != self.files[path].look {
                refuse!("execution.result: host file changed since capture");
            }
            fs::remove_file(real)?;
        }
        let kept = made.into_iter().map(|(path, (digest, _))| {
            let (look, fixed) =
                (host::look(&self.from.join(&path))?, self.files.get(&path).is_some_and(|kept| kept.fixed));
            Ok((path, Kept { look, digest, fixed }))
        });
        self.files = kept.collect::<Result<_>>()?;
        Ok([written, removed].concat())
    }

    /// Reads the whole room, each file into a second copy that nothing in the room reaches.
    fn look_through(&mut self, path: &str, aside: &Path, made: &mut Made) -> Result<()> {
        for entry in fs::read_dir(self.root.join(path))? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else { refuse!("{NOT_PUBLISHABLE}") };
            let (own, look) = (under(path, &name), host::look(&entry.path())?);
            let is_fixed = self.files.get(&own).is_some_and(|kept| kept.fixed);
            let may_be_secret = if look.is_folder() { self.leads_to_lent(&own) } else { is_fixed };
            let is_plain = look.is_folder() || look.is_file() && look.links == 1;
            let named = secret::path(&own).filter(|_| !may_be_secret);
            if !is_plain || self.is_barred(&name, &own) || named.is_some() {
                self.caught = named.map(|kind| (kind, true));
                refuse!("{NOT_PUBLISHABLE}");
            }
            if look.is_folder() {
                host::private_folder(&aside.join(&own))?;
                self.look_through(&own, aside, made)?;
                continue;
            }
            let (digest, look) = match copy_file(&entry.path(), &aside.join(&own), is_fixed)? {
                Ok(copied) => copied,
                Err(kind) => {
                    self.caught = Some((kind, false));
                    refuse!("execution.result: credential-like output is not publishable");
                }
            };
            if self.files.get(&own).is_some_and(|kept| kept.fixed && kept.digest != digest) {
                refuse!("execution.readOverrides: read exceptions cannot modify the authorized file");
            }
            made.insert(own, (digest, look));
        }
        Ok(())
    }

    /// Whether the project is as it was when it was copied.
    fn is_untouched(&self, made: &Made) -> Result<()> {
        for (path, id) in &self.folders {
            let real = self.from.join(path);
            if plain(&real).is_none_or(|found| found != real) || !host::look(&real).is_ok_and(|look| look.id == *id) {
                refuse!("execution.checkout: captured directory was replaced");
            }
        }
        for (path, kept) in &self.files {
            if !host::look(&self.from.join(path)).is_ok_and(|look| look == kept.look) {
                refuse!("execution.result: host file changed since capture");
            }
            if kept.fixed && !made.contains_key(path) {
                refuse!("execution.readOverrides: read exceptions cannot delete the authorized file");
            }
        }
        Ok(())
    }

    /// Whether a file may go where it says: on the way there is no link, and at the end nothing that the room did not
    /// see.
    fn can_be_written(&self, path: &str) -> Result<()> {
        let mut here = self.from.clone();
        let mut parts = Path::new(path).components().peekable();
        while let Some(part) = parts.next() {
            let Component::Normal(name) = part else { refuse!("execution.result: output must stay in checkout") };
            here.push(name);
            let look = match host::look(&here) {
                Ok(look) => look,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error.into()),
            };
            let is_last = parts.peek().is_none();
            if !is_last && !look.is_folder() || is_last && !self.files.contains_key(path) {
                refuse!("execution.result: output would replace a hidden or linked host path");
            }
        }
        Ok(())
    }

    fn write(&mut self, path: &str, from: &Path, look: &Look) -> Result<()> {
        self.make_parents(path)?;
        let real = self.from.join(path);
        let mut file = match self.files.get(path) {
            None => host::make_file(&real, look)?,
            Some(kept) => {
                let mut file = host::open_itself(&real, true)?;
                // On some systems to open a file for writing already changes one of its times.
                let now = host::look_at(&file)?;
                let is_same = now == kept.look
                    || now == (Look { changed: now.changed, ..kept.look }) && digest_of(&file)? == kept.digest;
                if !is_same {
                    refuse!("execution.result: host file changed before write");
                }
                file.rewind()?;
                file
            }
        };
        let written = io::copy(&mut host::open_itself(from, false)?, &mut file)?;
        // Of the open file, not of a path that may lead elsewhere by now.
        file.set_len(written)?;
        Ok(())
    }

    fn make_parents(&mut self, path: &str) -> Result<()> {
        for (end, _) in path.match_indices('/') {
            let own = &path[..end];
            let real = self.from.join(own);
            if let Err(error) = fs::create_dir(&real)
                && error.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(error.into());
            }
            let look = host::look(&real)?;
            if !look.is_folder() || plain(&real).is_none_or(|found| found != real) {
                refuse!("execution.result: expected a real checkout directory");
            }
            self.folders.insert(own.into(), look.id);
        }
        Ok(())
    }
}
