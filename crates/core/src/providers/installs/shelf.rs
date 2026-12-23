//! The releases of an agent on disk: a folder for each version, and a small file that names the one in use.
//!
//! A folder has the name of its version only once it is complete. What is not a release yet, or not any more, has a
//! name that starts with a dot, which no version does.

use super::super::file::is_plain;
use crate::{disk::write_whole, error::log};
use api::Time;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const IN_USE: &str = ".in-use";

pub struct Shelf(PathBuf);

/// The release an agent is started from.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    pub installed_at: Time,
}

impl Shelf {
    /// `dir` is the data folder.
    pub fn new(dir: &Path, provider: &str) -> Self {
        Self::at(dir.join("agents").join(provider))
    }

    pub fn at(folder: PathBuf) -> Self {
        Self(folder)
    }

    pub fn folder(&self, version: &str) -> PathBuf {
        self.0.join(version)
    }

    pub fn in_use(&self) -> Option<Release> {
        let release: Release = serde_json::from_slice(&fs::read(self.0.join(IN_USE)).ok()?).ok()?;
        (is_plain(&release.version) && self.folder(&release.version).is_dir()).then_some(release)
    }

    pub fn put_in_use(&self, version: &str) -> io::Result<()> {
        let release = Release { version: version.into(), installed_at: Time::now() };
        write_whole(&self.0.join(IN_USE), serde_json::to_vec(&release)?)
    }

    pub fn put_away(&self) -> io::Result<()> {
        fs::remove_file(self.0.join(IN_USE))
    }

    /// Where the file with this digest is downloaded to. What there is of any other goes.
    pub fn part(&self, digest: &str) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.0)?;
        let part = self.0.join(format!(".{digest}.part"));
        for path in self.all()?.filter(|path| is_part(path) && *path != part) {
            fs::remove_file(path)?;
        }
        Ok(part)
    }

    /// An empty folder, for a release to be put together in.
    pub fn bench(&self) -> io::Result<PathBuf> {
        let bench = self.0.join(".bench");
        if bench.exists() {
            fs::remove_dir_all(&bench)?;
        }
        fs::create_dir(&bench)?;
        Ok(bench)
    }

    /// Deletes every release that is not in use and that no program of `at_work` is in. A download that stopped halfway
    /// stays, to be gone on with.
    pub fn clear(&self, at_work: &[String]) {
        let used = self.in_use().map(|release| self.folder(&release.version));
        for path in self.all().into_iter().flatten() {
            let kept = Some(&path) == used.as_ref() || path.ends_with(IN_USE) || is_part(&path);
            if !kept && !at_work.iter().any(|program| Path::new(program).starts_with(&path)) {
                // Windows moves no folder that something runs from, so a release goes as a whole or not at all.
                let gone = self.0.join(".gone");
                let done = fs::rename(&path, &gone).and_then(|()| fs::remove_dir_all(&gone));
                if let Err(error) = done {
                    log!("{} stays for now: {error}", path.display());
                }
            }
        }
    }

    fn all(&self) -> io::Result<impl Iterator<Item = PathBuf> + use<>> {
        Ok(fs::read_dir(&self.0)?.filter_map(|entry| Some(entry.ok()?.path())))
    }
}

fn is_part(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "part")
}
