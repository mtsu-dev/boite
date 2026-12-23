//! Takes the files of a release out of its archive.
//!
//! An archive is a stranger's. Nothing it says decides what is written: only the files that the agent's own file lists
//! are, under the paths it lists, and each must be a plain file of exactly the announced size.

mod tar;
mod zip;

pub use zip::{names, unzip};

use super::super::file::{Format, InstallFile};
use anyhow::{Context, Result, bail, ensure};
use flate2::read::GzDecoder;
use std::{
    fs::{self, File},
    io::{self, BufReader, Read},
    path::Path,
};

/// How much an archive may hold besides what is asked of it.
const SPARE: u64 = 256 << 20;
/// How much there may be in one whose files have no size.
const LARGEST: u64 = 2 << 30;
/// The size of a file that nobody announced.
const ANY: u64 = 0;

/// The files that nobody found yet, and where they go.
struct Wanted<'a> {
    missing: Vec<&'a InstallFile>,
    into: &'a Path,
}

pub fn unpack(archive: &Path, format: Format, files: &[InstallFile], into: &Path) -> Result<()> {
    let mut wanted = Wanted { missing: files.iter().collect(), into };
    match format {
        Format::Binary => {
            let file = wanted.missing.pop().context("it lists no file")?;
            is_as_announced(file, fs::metadata(archive)?.len())?;
            let to = into.join(plain(&file.path));
            fs::create_dir_all(to.parent().unwrap_or(into))?;
            fs::rename(archive, &to)?;
            host::make_program(&to)?;
        }
        Format::Zip => zip::unpack(BufReader::new(File::open(archive)?), &mut wanted)?,
        Format::Tgz => {
            let whole = files.iter().map(|file| file.bytes).sum::<u64>() + SPARE;
            tar::unpack(GzDecoder::new(BufReader::new(File::open(archive)?)).take(whole), &mut wanted)?;
        }
    }
    match wanted.missing.first() {
        Some(file) => bail!("the archive does not hold {}", file.path),
        None => Ok(()),
    }
}

/// Takes one file out of a package of npm, which says nowhere how large it is. `false` when it is not in there.
pub fn unpack_one(archive: &Path, path: &str, into: &Path) -> Result<bool> {
    let file = InstallFile { path: path.into(), bytes: ANY };
    let mut wanted = Wanted { missing: vec![&file], into };
    tar::unpack(GzDecoder::new(BufReader::new(File::open(archive)?)).take(LARGEST), &mut wanted)?;
    Ok(wanted.missing.is_empty() && fs::metadata(into.join(path))?.len() > 0)
}

impl<'a> Wanted<'a> {
    /// The file that an entry is, if it is asked for. One that would be somewhere else spoils the whole archive.
    fn take(&mut self, name: &[u8]) -> Result<Option<&'a InstallFile>> {
        let name = plain(&String::from_utf8_lossy(name));
        if name.is_empty() || name.ends_with('/') {
            return Ok(None);
        }
        let bytes = name.as_bytes();
        let is_rooted = name.starts_with('/') || bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        ensure!(
            !is_rooted && !name.split('/').any(|part| part == ".."),
            "the archive holds an entry that escapes its directory: {name}"
        );
        let at = self.missing.iter().position(|file| plain(&file.path) == name);
        Ok(at.map(|at| self.missing.swap_remove(at)))
    }

    /// `size` is what the archive says of the file that `from` starts with.
    fn write(&self, from: impl Read, size: u64, file: &InstallFile) -> Result<()> {
        let path = self.into.join(plain(&file.path));
        fs::create_dir_all(path.parent().unwrap_or(self.into))?;
        is_as_announced(file, size)?;
        // One byte more than announced is enough to know.
        let mut to = File::create_new(&path)?;
        let written = io::copy(&mut from.take(size + 1), &mut to)?;
        is_as_announced(file, written)?;
        // A release that a power cut emptied would still have the name of a whole one.
        to.sync_all()?;
        host::make_program(&path)?;
        Ok(())
    }
}

fn plain(path: &str) -> String {
    path.replace('\\', "/")
}

fn is_as_announced(file: &InstallFile, bytes: u64) -> Result<()> {
    let InstallFile { path, bytes: announced } = file;
    ensure!([bytes, ANY].contains(announced), "{path} unpacked to {bytes} bytes, the descriptor expected {announced}");
    Ok(())
}
