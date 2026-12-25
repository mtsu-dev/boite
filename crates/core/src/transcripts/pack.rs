//! Files put in a pack, and taken away once the pack is known to hold them.

use crate::error::Result;
use anyhow::ensure;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// The agents write the same things again and again, far apart.
const LEVEL: i32 = 9;
const WINDOW: u32 = 27;

/// A file, as it was when it was looked at.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub path: PathBuf,
    pub bytes: u64,
    pub written: SystemTime,
}

impl Seen {
    /// `None` for one that is gone, and for a link: what it leads to may be of somebody else.
    pub fn of(path: &Path) -> Option<Self> {
        let about = fs::symlink_metadata(path).ok().filter(fs::Metadata::is_file)?;
        Some(Self { path: path.into(), bytes: about.len(), written: about.modified().ok()? })
    }

    /// Takes the file away, unless somebody wrote to it since. Gives the bytes that this frees.
    pub fn remove(&self) -> Result<u64> {
        if Self::of(&self.path).as_ref() != Some(self) {
            return Ok(0);
        }
        fs::remove_file(&self.path)?;
        Ok(self.bytes)
    }
}

/// Every file of a folder and of those in it.
pub fn all(folder: &Path) -> Vec<Seen> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    entries
        .flat_map(
            |path| if path.is_dir() && !path.is_symlink() { all(&path) } else { Seen::of(&path).into_iter().collect() },
        )
        .collect()
}

pub fn weight<'a>(files: impl IntoIterator<Item = &'a Seen>) -> u64 {
    files.into_iter().map(|file| file.bytes).sum()
}

/// What is said in a file. Codex packs the old ones itself.
pub fn open(path: &Path) -> io::Result<Box<dyn Read>> {
    let file = File::open(path)?;
    let is_packed = path.extension().is_some_and(|kind| kind == "zst");
    Ok(if is_packed { Box::new(zstd::Decoder::new(file)?) } else { Box::new(file) })
}

/// Packs a file. This fails unless the pack gives back every byte of it, and nobody wrote to it meanwhile. Gives the
/// weight of the pack.
pub fn pack(file: &Seen, to: &Path) -> Result<u64> {
    let bytes = write(
        to,
        |pack| Ok(io::copy(&mut open(&file.path)?, pack).map(drop)?),
        |part| {
            let whole = hash(open(&file.path)?)?;
            ensure!(
                hash(zstd::Decoder::new(File::open(part)?)?)? == whole,
                "{} was not packed whole",
                file.path.display()
            );
            ensure!(Seen::of(&file.path).as_ref() == Some(file), "{} was written to", file.path.display());
            Ok(())
        },
    )?;
    Ok(bytes)
}

/// Writes a pack, which takes its name once it is whole and `right`.
pub fn write(
    to: &Path,
    fill: impl FnOnce(&mut dyn Write) -> Result<()>,
    right: impl FnOnce(&Path) -> anyhow::Result<()>,
) -> Result<u64> {
    fs::create_dir_all(to.parent().unwrap_or(to))?;
    let part = to.with_extension("part");
    let written: Result<u64> = (|| {
        let mut pack = zstd::Encoder::new(File::create(&part)?, LEVEL)?;
        pack.long_distance_matching(true)?;
        pack.window_log(WINDOW)?;
        fill(&mut pack)?;
        let file = pack.finish()?;
        file.sync_all()?;
        right(&part)?;
        fs::rename(&part, to)?;
        Ok(file.metadata()?.len())
    })();
    if written.is_err() {
        // It would count as one of the packs.
        drop(fs::remove_file(&part));
    }
    written
}

fn hash(mut from: impl Read) -> io::Result<Vec<u8>> {
    let mut hash = Sha256::new();
    io::copy(&mut from, &mut hash)?;
    Ok(hash.finalize().to_vec())
}

/// Takes the images out of a pack. Their place stays, with what kind they were.
pub fn strip(pack: &Path) -> Result<()> {
    let lines = BufReader::new(zstd::Decoder::new(File::open(pack)?)?).lines();
    let copy = |out: &mut dyn Write| {
        for line in lines {
            let line = line?;
            // One that is no JSON holds no image that anything would find.
            let stripped = serde_json::from_str(&line).map(|mut value: Value| {
                blank(&mut value);
                value.to_string()
            });
            writeln!(out, "{}", stripped.unwrap_or(line))?;
        }
        Ok(())
    };
    write(pack, copy, |_| Ok(())).map(drop)
}

pub fn blank(value: &mut Value) {
    match value {
        Value::String(text) if text.starts_with("data:image/") => {
            text.truncate(text.find(',').map_or(text.len(), |comma| comma + 1));
        }
        Value::Array(items) => items.iter_mut().for_each(blank),
        Value::Object(fields) => {
            let kind = ["media_type", "mimeType"].into_iter().find_map(|name| fields.get(name)?.as_str());
            if kind.is_some_and(|kind| kind.starts_with("image/")) && fields.contains_key("data") {
                fields.insert("data".into(), "".into());
            }
            fields.values_mut().for_each(blank);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_that_fails_leaves_nothing() {
        let folder = std::env::temp_dir().join(format!("boite-pack-{}", std::process::id()));
        let to = folder.join("said.jsonl.zst");
        let refuses = |_: &Path| anyhow::bail!("it was written to");
        assert!(write(&to, |pack| Ok(writeln!(pack, "a line")?), refuses).is_err());
        assert!(folder.is_dir() && all(&folder).is_empty());
        fs::remove_dir_all(folder).unwrap();
    }
}
