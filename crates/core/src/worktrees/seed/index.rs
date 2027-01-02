//! The index of git, as far as the times in it: they have it believe that it read a file.

use crate::error::{Result, refuse};
use host::subvolume;
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use std::{
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    thread,
    time::{Duration, SystemTime},
};

/// How many files are dated at once.
const HANDS: usize = 4;
/// What comes before the name of a file, and the sum at the end.
const HEAD: usize = 62;
const SUM: usize = 20;
const LINK: u32 = 0o160000;
/// Where an entry has what the folder knows of its file: two times of two numbers each, and how long it is.
const KNOWN: [usize; 5] = [0, 4, 8, 12, 36];

/// Dates every file of an index as written now, for tools that build what is newer than what they built, and gives the
/// index that knows it: git reads none of them again. So each has to be as git wrote it: a power cut can leave one empty,
/// and any program can write in them.
pub(super) fn date(folder: &Path, index: &Path) -> Result<Vec<u8>> {
    let mut bytes = fs::read(index)?;
    let entries = entries(&bytes)?;
    // Git reads a file again that is as new as its index.
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(now.saturating_sub(1));
    let dated = |part: &[(usize, Range<usize>)]| -> io::Result<Vec<(usize, [u32; 5])>> {
        part.iter()
            .map(|(entry, name)| {
                let file = folder.join(path(&bytes[name.clone()]));
                if KNOWN.map(|place| number(&bytes, entry + place)) != subvolume::known(&file)?.map(Some) {
                    return Err(io::Error::other("a file is not as git wrote it"));
                }
                subvolume::date(&file, at)?;
                Ok((*entry, subvolume::known(&file)?))
            })
            .collect()
    };
    let known = thread::scope(|scope| {
        let hands: Vec<_> =
            entries.chunks(entries.len().div_ceil(HANDS).max(1)).map(|part| scope.spawn(move || dated(part))).collect();
        hands
            .into_iter()
            .map(|hand| hand.join().unwrap_or_else(|_| Err(io::Error::other("a file has no date"))))
            .collect::<io::Result<Vec<_>>>()
    })?;
    for (entry, known) in known.into_iter().flatten() {
        for (place, number) in KNOWN.into_iter().zip(known) {
            bytes[entry + place..][..4].copy_from_slice(&number.to_be_bytes());
        }
    }
    let end = bytes.len() - SUM;
    let sum = digest(&SHA1_FOR_LEGACY_USE_ONLY, &bytes[..end]);
    bytes[end..].copy_from_slice(sum.as_ref());
    Ok(bytes)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Where each file of it begins, and where its name is. The folder of another repository is none.
fn entries(bytes: &[u8]) -> Result<Vec<(usize, Range<usize>)>> {
    let read = || {
        let is_known = bytes.starts_with(b"DIRC") && matches!(number(bytes, 4)?, 2 | 3);
        let mut entries = vec![];
        let mut at = 12;
        for _ in 0..number(bytes, 8).filter(|_| is_known)? {
            let has_more = bytes.get(at + 60)? & 0x40 != 0;
            let name = at + HEAD + if has_more { 2 } else { 0 };
            let end = name + bytes.get(name..)?.iter().position(|byte| *byte == 0)?;
            if number(bytes, at + 24)? & 0o170000 != LINK {
                entries.push((at, name..end));
            }
            // One to eight zeros, up to a whole number of eights.
            at += (end - at + 8) & !7;
        }
        (at + SUM <= bytes.len()).then_some(entries)
    };
    let Some(entries) = read() else { refuse!("git wrote an index of another kind") };
    Ok(entries)
}

#[cfg(unix)]
fn path(name: &[u8]) -> PathBuf {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    OsStr::from_bytes(name).into()
}

#[cfg(not(unix))]
fn path(name: &[u8]) -> PathBuf {
    String::from_utf8_lossy(name).into_owned().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_found_in_an_index_and_the_folder_of_another_repository_is_none() {
        let entry = |mode: u32, name: &str| {
            let mut entry = vec![0; HEAD];
            entry[24..28].copy_from_slice(&mode.to_be_bytes());
            entry.extend(name.as_bytes());
            entry.resize((entry.len() + 8) & !7, 0);
            entry
        };
        let all = [entry(0o100_644, "a"), entry(LINK, "other"), entry(0o120_000, "link/ab"), entry(0o100_755, "z")];
        let mut index = [&b"DIRC"[..], &2u32.to_be_bytes(), &4u32.to_be_bytes(), &all.concat()].concat();
        index.extend([0; SUM]);
        let names: Vec<_> = entries(&index).unwrap().into_iter().map(|(_, name)| index[name].to_vec()).collect();
        assert_eq!(names, [&b"a"[..], b"link/ab", b"z"]);
        index[7] = 4;
        assert!(entries(&index).is_err(), "names are shorter in this kind");
    }
}
