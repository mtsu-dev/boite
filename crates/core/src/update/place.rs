//! Where `boite install` puts Boite: a folder for each release, and `current`, a link to the one in use. Whoever starts
//! Boite goes through the link, so a rename is all it takes to be another one.

use super::VERSION;
use crate::providers::Shelf;
use anyhow::{Context, Result, ensure};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

pub struct Place {
    root: PathBuf,
    /// The release this program is from.
    pub version: String,
}

impl Place {
    /// `None` for a program that is somewhere else.
    pub fn of(program: &Path) -> Option<Self> {
        let folder = program.canonicalize().ok()?.parent()?.to_path_buf();
        let version = folder.file_name()?.to_str()?.to_string();
        let root = folder.parent().filter(|releases| releases.ends_with("releases"))?.parent()?;
        // Windows gives a real path a form that some of its own programs do not take.
        let root = PathBuf::from(root.to_str()?.trim_start_matches(r"\\?\"));
        root.join("current").is_dir().then_some(Self { root, version })
    }

    /// Puts the release that `program` is from at `root`, and in use.
    pub fn install(root: &Path, program: &Path) -> Result<Self> {
        let from = program.parent().context("a program is in a folder")?;
        ensure!(from.join("ui/index.html").is_file(), "{} is no release: it has no interface", from.display());
        let place = Self { root: root.into(), version: VERSION.clone() };
        fs::create_dir_all(root.join("releases"))?;
        let (releases, program) = (place.releases(), place.program());
        let release = releases.folder(&place.version);
        if !release.is_dir() {
            let bench = releases.bench()?;
            copy(&from.join("ui"), &bench.join("ui"))?;
            for file in [program.file_name().unwrap_or_default(), "LICENSE".as_ref(), "NOTICES".as_ref()] {
                if from.join(file).is_file() {
                    fs::copy(from.join(file), bench.join(file))?;
                }
            }
            fs::rename(bench, release)?;
        }
        place.turn_to(&place.version)?;
        Ok(place)
    }

    /// The program in use, whichever release that is.
    pub fn program(&self) -> PathBuf {
        self.root.join("current").join(format!("boite{}", env::consts::EXE_SUFFIX))
    }

    pub fn releases(&self) -> Shelf {
        Shelf::at(self.root.join("releases"))
    }

    pub fn turn_to(&self, version: &str) -> io::Result<()> {
        host::turn_link(&self.root.join("current"), &self.releases().folder(version))
    }
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let from = entry?.path();
        let to = to.join(from.file_name().unwrap_or_default());
        if from.is_dir() {
            copy(&from, &to)?;
        } else {
            fs::copy(from, to)?;
        }
    }
    Ok(())
}
