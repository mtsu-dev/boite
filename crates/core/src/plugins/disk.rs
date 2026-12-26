//! What is installed. The folder of a plugin says so, `plugins/<id>`: its record, its program and its interface. That
//! is all an install writes, so an uninstall takes the folder away and nothing else.
//!
//! One that runs from the folder of its author has only the record there. The rest is read where it is, every time, so
//! that an edit counts at once.

use super::{
    access, brings,
    manifest::{Checked, FILE, Place, is_id},
};
use crate::{
    App,
    disk::write_whole,
    error::{Result, log, refuse},
    order,
};
use api::{
    Time,
    plugins::{InterfaceFiles, Manifest, Origin, Rejected, Source},
};
use host::task::spawn_blocking;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

const RECORD: &str = "installed.json";
/// What comes, what it takes the place of, and what goes. No id begins with a dot.
const NEW: &str = ".new-";
const OLD: &str = ".old-";
const GONE: &str = ".gone-";

/// What the record holds.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record<M> {
    schema: u8,
    origin: Origin,
    source: Option<Source>,
    #[serde(default, skip_serializing_if = "api::none")]
    dev_path: Option<PathBuf>,
    installed_at: Time,
    manifest: M,
    /// The digests of its interface, which are the names it has here.
    #[serde(default, skip_serializing_if = "api::none")]
    ui: Option<InterfaceFiles>,
}

#[derive(Clone, Debug)]
pub struct Installed {
    pub manifest: Manifest,
    pub source: Option<Source>,
    /// Where its author works on it.
    pub dev: Option<PathBuf>,
    pub folder: PathBuf,
    pub pages: InterfaceFiles,
}

impl Installed {
    pub fn program(&self) -> Option<PathBuf> {
        Some(self.dev.as_ref().unwrap_or(&self.folder).join(brings::file(&self.manifest)?))
    }
}

pub enum OnDisk {
    Nothing,
    /// It cannot run, and this says why.
    Broken(String),
    Rejected(Rejected),
    Installed(Box<Installed>),
}

impl OnDisk {
    pub fn installed(self) -> Option<Installed> {
        if let Self::Installed(plugin) = self { Some(*plugin) } else { None }
    }
}

pub fn root(app: &'static App) -> PathBuf {
    app.dir.join("plugins")
}

pub fn folder(app: &'static App, id: &str) -> PathBuf {
    root(app).join(id)
}

/// Every plugin that has a record, in the order of their ids.
pub fn ids(app: &'static App) -> BTreeSet<String> {
    let entries = fs::read_dir(root(app)).into_iter().flatten().flatten();
    let named = entries.filter(|entry| entry.path().join(RECORD).is_file());
    named.filter_map(|entry| entry.file_name().into_string().ok()).filter(|name| is_id(name)).collect()
}

/// What the folder of a plugin holds at the moment.
pub fn look(app: &'static App, id: &str) -> OnDisk {
    let folder = folder(app, id);
    for path in [&root(app), &folder] {
        if path.is_symlink() {
            return OnDisk::Broken(format!("plugin path {} must not be a symbolic link", path.display()));
        }
    }
    let file = folder.join(RECORD);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return OnDisk::Nothing,
        Err(error) => return OnDisk::Broken(format!("{} cannot be read ({error}). Reinstall {id}.", file.display())),
    };
    let record: Record<Value> = match serde_json::from_str(&text) {
        Ok(record) => record,
        Err(error) => {
            return OnDisk::Broken(format!("{} is not readable JSON ({error}). Reinstall {id}.", file.display()));
        }
    };
    match read(id, &file.to_string_lossy(), folder, record) {
        Ok(Ok(plugin)) => match plugin.program().filter(|program| !program.exists()) {
            None => OnDisk::Installed(Box::new(plugin)),
            Some(program) => {
                let again =
                    if plugin.dev.is_some() { "Build it, then run boite plugin dev again for" } else { "Reinstall" };
                OnDisk::Broken(format!("{} is missing. {again} {id}.", program.display()))
            }
        },
        Ok(Err(changed)) => {
            access::revoke(app, id);
            OnDisk::Broken(changed)
        }
        Err(rejected) => OnDisk::Rejected(rejected),
    }
}

/// The error inside is of a folder that asks for more than its owner agreed to.
fn read(id: &str, file: &str, folder: PathBuf, record: Record<Value>) -> Checked<Result<Installed, String>> {
    let is_dev = record.dev_path.is_some();
    let place = Place { file, within: "manifest.", is_dev };
    let mut manifest = place.manifest(&record.manifest)?;
    if manifest.id != id {
        let expected = format!("{id}, the name of {}", folder.display());
        return Err(place.refusal("id", expected, &manifest.id));
    }
    if let Some(dev) = &record.dev_path {
        let (file, now) = in_folder(dev)?;
        if now.id != id {
            let expected =
                format!("{id}, the id it was added under; remove it and run boite plugin dev again to change it");
            return Err(Place { file: &file, within: "", is_dev }.refusal("id", expected, &now.id));
        }
        if let Some(changed) = brings::authority_change(&manifest, &now) {
            return Ok(Err(format!(
                "{file} changed {changed} since boite plugin dev loaded it. Run boite plugin dev {} again to load it.",
                dev.display()
            )));
        }
        manifest = now;
    }
    Ok(Ok(Installed {
        manifest,
        source: record.source,
        dev: record.dev_path,
        folder,
        pages: record.ui.unwrap_or_default(),
    }))
}

/// The manifest of a folder that its author works in, as it is now, and where it is.
pub fn in_folder(folder: &Path) -> Checked<(String, Manifest)> {
    let path = folder.join(FILE);
    let file = path.to_string_lossy().into_owned();
    let place = Place { file: &file, within: "", is_dev: true };
    let text = fs::read_to_string(&path).map_err(|error| {
        place.refusal("(file)", format!("a readable {FILE} in {}", folder.display()), &error.to_string())
    })?;
    let manifest = place.read(&text)?;
    Ok((file, manifest))
}

/// Writes that a folder of this machine is a plugin.
pub fn record_dev(app: &'static App, folder: &Path, manifest: &Manifest) -> Result<()> {
    let (origin, installed_at) = (Origin::Dev, Time::now());
    let dev_path = Some(folder.to_path_buf());
    let record = Record { schema: 1, origin, source: None, dev_path, installed_at, manifest, ui: None };
    let path = self::folder(app, &manifest.id).join(RECORD);
    Ok(write_whole(&path, serde_json::to_vec_pretty(&record)?)?)
}

/// A release that is being brought, in a folder of its own. It goes again unless it [takes its place](Self::activate).
pub struct Coming {
    root: PathBuf,
    id: String,
    pub folder: PathBuf,
}

impl Drop for Coming {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Coming {
    pub fn new(app: &'static App, id: &str) -> Result<Self> {
        let root = root(app);
        let folder = root.join(format!("{NEW}{id}"));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder)?;
        Ok(Self { root, id: id.into(), folder })
    }

    pub fn record(&self, manifest: &Manifest, source: Option<Source>, ui: InterfaceFiles) -> Result<()> {
        let origin = if source.is_some() { Origin::Url } else { Origin::Recommended };
        let ui = (ui != InterfaceFiles::default()).then_some(ui);
        let record = Record { schema: 1, origin, source, dev_path: None, installed_at: Time::now(), manifest, ui };
        Ok(fs::write(self.folder.join(RECORD), serde_json::to_vec_pretty(&record)?)?)
    }

    /// Puts it in the place of `last`, whose files stay aside until this one is known to work. Whatever else is in the
    /// folder stays there: a plugin may keep something of its own beside its program.
    pub fn activate(self, last: Option<&Installed>) -> Result<Swap> {
        let folder = self.root.join(&self.id);
        let is_first = last.is_none();
        let swap = Swap { old: self.root.join(format!("{OLD}{}", self.id)), folder, is_first, is_settled: false };
        fs::create_dir_all(&swap.old)?;
        fs::create_dir_all(&swap.folder)?;
        let file = last.and_then(|last| brings::file(&last.manifest));
        for name in [RECORD, "ui"].into_iter().chain(file.as_deref()) {
            if swap.folder.join(name).exists() {
                fs::rename(swap.folder.join(name), swap.old.join(name))?;
            }
        }
        put(&self.folder, &swap.folder)?;
        Ok(swap)
    }
}

/// Moves what is in a folder into another one, the record last: with it there, everything is.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    let mut names: Vec<_> = fs::read_dir(from)?.flatten().map(|entry| entry.file_name()).collect();
    order::by_key(&mut names, |name| name == RECORD);
    for name in names {
        if to.join(&name).is_dir() {
            fs::remove_dir_all(to.join(&name))?;
        }
        fs::rename(from.join(&name), to.join(&name))?;
    }
    Ok(())
}

/// A release in the place of the one before, which comes back unless this one is [settled](Self::settle).
pub struct Swap {
    folder: PathBuf,
    old: PathBuf,
    is_first: bool,
    is_settled: bool,
}

impl Swap {
    pub fn settle(mut self) {
        self.is_settled = true;
        away(&self.old);
    }
}

impl Drop for Swap {
    fn drop(&mut self) {
        if self.is_settled {
            return;
        }
        let done = if self.is_first { fs::remove_dir_all(&self.folder) } else { put(&self.old, &self.folder) };
        let _ = fs::remove_dir_all(&self.old);
        if let Err(error) = done {
            log!("{} did not come back: {error}", self.folder.display());
        }
    }
}

/// Takes a folder away at once, and what is in it as soon as the system lets go of it.
fn away(folder: &Path) {
    let name = folder.file_name().unwrap_or_default().to_string_lossy().replace(OLD, "");
    let gone = folder.with_file_name(format!("{GONE}{name}"));
    let _ = fs::remove_dir_all(&gone);
    let _ = fs::rename(folder, &gone);
    let _ = fs::remove_dir_all(gone);
}

pub async fn remove(app: &'static App, id: &str) -> Result<()> {
    let folder = folder(app, id);
    let gone = folder.clone();
    // Windows holds a program for a moment after it ended, and then nothing around it moves.
    let removed = spawn_blocking(move || {
        away(&gone);
        host::remove_folder(&gone)
    });
    if let Err(error) = removed.await? {
        refuse!("could not remove {}: another program still uses it ({error}).", folder.display());
    }
    Ok(())
}

/// Puts back what an update had not settled when the core went, and throws away what is left of the others.
pub fn tidy(app: &'static App) {
    for entry in fs::read_dir(root(app)).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_prefix(OLD).filter(|_| entry.path().join(RECORD).exists()) {
            match put(&entry.path(), &folder(app, id)) {
                Ok(()) => log!("plugin {id}: an update that did not finish was rolled back"),
                Err(error) => log!("plugin {id}: its last version did not come back: {error}"),
            }
        }
        if [NEW, OLD, GONE, super::source::FOLDER].iter().any(|start| name.starts_with(start)) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
