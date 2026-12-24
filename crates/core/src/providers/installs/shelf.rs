//! The releases of an agent on disk.
//!
//! Each has a folder of `releases`, named by its version, and `current` leads to the one in use. The note in it is the
//! only proof that a release is whole.

use super::super::file::{Install, is_plain};
use crate::{
    disk::write_whole,
    error::{Result, log, refuse},
};
use api::Time;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Component, Path, PathBuf},
};

const NOTE: &str = ".install-complete.json";
const PART: &str = ".zip.part";

pub struct Shelf {
    folder: PathBuf,
    releases: PathBuf,
    downloads: PathBuf,
}

/// The release an agent is started from.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    files: Vec<String>,
    pub installed_at: Time,
}

/// Which file a download is of, to go on with no other.
#[derive(Serialize, Deserialize)]
struct Download {
    url: String,
    sha256: String,
    /// What its server calls it.
    #[serde(default)]
    validator: Option<String>,
}

impl Download {
    fn is_of(&self, install: &Install) -> bool {
        self.url == install.url && self.sha256.eq_ignore_ascii_case(&install.sha256)
    }
}

impl Shelf {
    /// `dir` is the data folder.
    pub fn new(dir: &Path, provider: &str) -> Self {
        let folder = dir.join("agents").join(provider);
        Self { releases: folder.join("releases"), downloads: folder.join("downloads"), folder }
    }

    /// One whose releases are right in a folder.
    pub fn at(folder: PathBuf) -> Self {
        Self { releases: folder.clone(), downloads: folder.clone(), folder }
    }

    pub fn home(&self) -> &Path {
        &self.folder
    }

    pub fn releases(&self) -> &Path {
        &self.releases
    }

    pub fn folder(&self, version: &str) -> PathBuf {
        self.releases.join(version)
    }

    /// Leads to the release in use, whichever that is.
    pub fn current(&self) -> PathBuf {
        self.folder.join("current")
    }

    /// The release in use, and the folder it is in for as long as something runs from it.
    pub fn in_use(&self) -> Result<Option<(Release, PathBuf)>> {
        let current = self.current();
        let note = current.join(NOTE);
        let text = match fs::read(&note) {
            Ok(text) => text,
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let release: Release = match serde_json::from_slice(&text) {
            Ok(release) => release,
            Err(error) => refuse!(
                "{}: invalid completion record: {error}. Uninstall this release before installing again.",
                note.display()
            ),
        };
        let real = fs::read_link(&current).map_or(current, |to| self.folder.join(to));
        Ok(Some((release, real)))
    }

    /// The one before goes only once the new one has its place.
    pub fn put_in_use(&self, install: &Install) -> io::Result<()> {
        let folder = self.folder(&install.version);
        let files = install.files.iter().map(|file| file.path.clone()).collect();
        let release = Release { version: install.version.clone(), files, installed_at: Time::now() };
        write_whole(&folder.join(NOTE), serde_json::to_vec_pretty(&release)?)?;
        self.lead_to(folder)
    }

    /// Has the release that another data folder uses, unless there is one here. It takes no room of its own where the
    /// disk can give a file a second name.
    pub fn take_over(&self, there: &Self) -> Result<()> {
        let Some((release, from)) = there.in_use()? else { return Ok(()) };
        if self.current().symlink_metadata().is_ok() {
            return Ok(());
        }
        let is_inside = |file: &String| Path::new(file).components().all(|part| matches!(part, Component::Normal(_)));
        if !is_plain(&release.version) || !release.files.iter().all(is_inside) {
            refuse!("its record names what is not in its folder");
        }
        let (bench, folder) = (self.bench()?, self.folder(&release.version));
        for file in release.files.iter().map(String::as_str).chain([NOTE]) {
            let (from, to) = (from.join(file), bench.join(file));
            fs::create_dir_all(to.parent().unwrap_or(&bench))?;
            fs::hard_link(&from, &to).or_else(|_| fs::copy(&from, &to).map(drop))?;
        }
        remove(&folder)?;
        fs::rename(bench, &folder)?;
        Ok(self.lead_to(folder)?)
    }

    fn lead_to(&self, folder: PathBuf) -> io::Result<()> {
        self.settle()?;
        let (current, before, next) = (self.current(), self.before(), self.folder.join("current.next"));
        remove(&next)?;
        let next = match host::link_folder(&folder, &next) {
            Ok(()) => next,
            Err(error) => {
                log!("{}: no link could be made ({error}), so the release itself is moved there", current.display());
                folder
            }
        };
        let had = current.symlink_metadata().is_ok();
        if had {
            fs::rename(&current, &before)?;
        }
        if let Err(error) = fs::rename(&next, &current) {
            if had {
                fs::rename(&before, &current)?;
            }
            return Err(error);
        }
        if let Err(error) = remove(&before) {
            log!("{} stays until the next start: {error}", before.display());
        }
        Ok(())
    }

    fn before(&self) -> PathBuf {
        self.folder.join("current.previous")
    }

    /// Ends the change of releases that a core did not live to end.
    pub fn settle(&self) -> io::Result<()> {
        let (current, before) = (self.current(), self.before());
        if before.symlink_metadata().is_err() {
            return Ok(());
        }
        let is_whole = |folder: &Path| folder.join(NOTE).exists();
        if current.symlink_metadata().is_ok() && (is_whole(&current) || !is_whole(&before)) {
            return remove(&before);
        }
        remove(&current)?;
        fs::rename(before, current)
    }

    /// Where a release is downloaded to. What there is of another file goes.
    pub fn part(&self, install: &Install) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.downloads)?;
        let part = self.downloads.join(format!("{}{PART}", install.version));
        came(&part, install)?;
        Ok(part)
    }

    /// An empty folder, for a release to be put together in.
    pub fn bench(&self) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.releases)?;
        let bench = self.releases.join(".bench");
        remove(&bench)?;
        fs::create_dir(&bench)?;
        Ok(bench)
    }

    /// Whether a link in its place leads what is written and deleted here somewhere else.
    pub fn leads_away(&self) -> bool {
        [&self.folder, &self.releases, &self.downloads].into_iter().any(|folder| is_link(folder))
    }

    /// Deletes every release that is not in use and that no program of `at_work` is in. `false` when one of them stays
    /// for such a program.
    pub fn clear(&self, at_work: &[String]) -> bool {
        if let Some(link) = [&self.folder, &self.releases].into_iter().find(|folder| is_link(folder)) {
            log!("{} is a link, so nothing behind it is deleted", link.display());
            return true;
        }
        let Ok(used) = host::real(self.current()) else { return true };
        let mut is_done = true;
        for path in all(&self.releases) {
            let is_used = host::real(&path).is_ok_and(|path| path == used) && !is_link(&path);
            if is_used {
                continue;
            }
            if at_work.iter().any(|program| Path::new(program).starts_with(&path)) {
                is_done = false;
            } else {
                // Windows moves no folder that something runs from, so a release goes as a whole or not at all.
                let gone = self.releases.join(".gone");
                if let Err(error) = fs::rename(&path, &gone).and_then(|()| remove(&gone)) {
                    log!("{} stays for now: {error}", path.display());
                }
            }
        }
        is_done
    }

    /// Deletes the downloads nobody goes on with: all but that of the version to `keep`.
    pub fn clear_downloads(&self, keep: Option<&str>) {
        let kept = keep.map(|version| format!("{version}{PART}"));
        let is_kept = |path: &Path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            kept.as_ref().is_some_and(|kept| name.starts_with(kept))
        };
        for path in all(&self.downloads).filter(|path| !is_link(&self.downloads) && !is_kept(path)) {
            if let Err(error) = remove(&path) {
                log!("{} stays for now: {error}", path.display());
            }
        }
    }
}

fn about(part: &Path) -> PathBuf {
    part.with_added_extension("json")
}

fn known(part: &Path) -> Option<Download> {
    serde_json::from_slice(&fs::read(about(part)).ok()?).ok()
}

/// How much of a file is in `part` already. What is there of another one goes.
pub fn came(part: &Path, install: &Install) -> io::Result<u64> {
    let length = fs::metadata(part).map_or(0, |part| part.len());
    let is_its = || length <= install.archive_bytes && known(part).is_some_and(|known| known.is_of(install));
    if length == 0 || is_its() {
        return Ok(length);
    }
    drop_part(part)?;
    Ok(0)
}

/// What the server calls the file that some of came to `part`.
pub fn same(part: &Path, install: &Install) -> Option<String> {
    known(part).filter(|known| known.is_of(install))?.validator
}

/// Remembers what is being downloaded to `part`. Without it the next try begins again.
pub fn note(part: &Path, install: &Install, named: Option<&str>) {
    let (url, sha256, validator) = (install.url.clone(), install.sha256.clone(), named.map(String::from));
    let text = serde_json::to_vec(&Download { url, sha256, validator }).expect("it is plain text");
    if let Err(error) = write_whole(&about(part), text) {
        log!("{}: {error}", part.display());
    }
}

/// Forgets what came of a download.
pub fn drop_part(part: &Path) -> io::Result<()> {
    remove(part)?;
    remove(&about(part))
}

fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|about| about.is_symlink())
}

fn all(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(folder).into_iter().flatten().filter_map(|entry| Some(entry.ok()?.path()))
}

/// Deletes whatever is there, and of a link only the link.
pub fn remove(path: &Path) -> io::Result<()> {
    let done = match path.symlink_metadata() {
        // What leads to a folder is one itself on Windows.
        Ok(about) if about.is_symlink() => fs::remove_file(path).or_else(|_| fs::remove_dir(path)),
        Ok(about) if about.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match done {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}
