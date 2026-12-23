//! A zip has the list of its files at its end.

use super::{super::super::file::InstallFile, Wanted};
use anyhow::{Context, Result, bail, ensure};
use flate2::read::DeflateDecoder;
use std::{
    fs::File,
    io::{BufReader, Cursor, Read, Seek, SeekFrom},
    path::Path,
};

/// A file that a zip holds.
struct Entry {
    name: Vec<u8>,
    /// Where it begins, what precedes it included.
    at: u32,
    packed: u32,
    size: u32,
    /// How it is packed.
    way: u16,
    is_plain: bool,
}

/// The names in a zip, with the size each says it has. A folder is none.
pub fn names(archive: &Path) -> Result<Vec<InstallFile>> {
    let entries = list(&mut BufReader::new(File::open(archive)?))?;
    let files = entries.into_iter().filter(|entry| !entry.name.ends_with(b"/"));
    files.map(|entry| Ok(InstallFile { path: String::from_utf8(entry.name)?, bytes: entry.size.into() })).collect()
}

/// The end of a zip says where its list is, which says where each file is. The sizes in front of the files themselves
/// can be missing, so only the list is believed.
fn list(zip: &mut (impl Read + Seek)) -> Result<Vec<Entry>> {
    const END: usize = 22;
    let length = zip.seek(SeekFrom::End(0))?;
    zip.seek(SeekFrom::Start(length.saturating_sub(END as u64 + 0xffff)))?;
    let mut tail = vec![];
    zip.read_to_end(&mut tail)?;
    let end =
        tail.windows(END).rposition(|bytes| bytes.starts_with(b"PK\x05\x06")).context("the archive is not a zip")?;
    let (count, size, start) = (u16_at(&tail, end + 10), u32_at(&tail, end + 12), u32_at(&tail, end + 16));
    ensure!(u64::from(start) + u64::from(size) <= length, "the archive has no list where it says");
    let mut list = vec![0; size as usize];
    zip.seek(SeekFrom::Start(start.into()))?;
    zip.read_exact(&mut list)?;

    let (mut at, mut entries) = (0, vec![]);
    for _ in 0..count {
        ensure!(list[at..].len() >= 46 && list[at..].starts_with(b"PK\x01\x02"), "the list of the archive is broken");
        let [name, extra, comment] = [28, 30, 32].map(|field| usize::from(u16_at(&list, at + field)));
        let entry = at;
        at += 46 + name + extra + comment;
        ensure!(at <= list.len(), "the list of the archive is broken");
        // What Unix calls the mode: a link, a device and a folder are not what was announced.
        let kind = u32_at(&list, entry + 38) >> 28;
        entries.push(Entry {
            name: list[entry + 46..entry + 46 + name].into(),
            at: u32_at(&list, entry + 42),
            packed: u32_at(&list, entry + 20),
            size: u32_at(&list, entry + 24),
            way: u16_at(&list, entry + 10),
            is_plain: kind == 0 || kind == 8,
        });
    }
    Ok(entries)
}

pub fn unpack(mut zip: impl Read + Seek, wanted: &mut Wanted) -> Result<()> {
    for entry in list(&mut zip)? {
        let Some(file) = wanted.take(&entry.name)? else { continue };
        wanted.write(entry.open(&mut zip)?, entry.size.into(), file)?;
    }
    Ok(())
}

/// The files of a small zip with their names, when all of them together are at `most` so long.
pub fn unzip(zip: &[u8], most: u64) -> Result<Vec<(String, Vec<u8>)>> {
    let (mut zip, mut files, mut left) = (Cursor::new(zip), vec![], most);
    for entry in list(&mut zip)?.into_iter().filter(|entry| !entry.name.ends_with(b"/")) {
        let mut file = vec![];
        entry.open(&mut zip)?.take(left + 1).read_to_end(&mut file)?;
        left = left.checked_sub(file.len() as u64).with_context(|| format!("it holds more than {most} bytes"))?;
        files.push((String::from_utf8_lossy(&entry.name).into_owned(), file));
    }
    Ok(files)
}

impl Entry {
    /// What it holds, unpacked as it is read.
    fn open<'a>(&self, zip: &'a mut (impl Read + Seek)) -> Result<Box<dyn Read + 'a>> {
        let name = String::from_utf8_lossy(&self.name);
        ensure!(self.is_plain, "{name} is not a plain file");
        let mut head = [0; 30];
        zip.seek(SeekFrom::Start(self.at.into()))?;
        zip.read_exact(&mut head)?;
        ensure!(head.starts_with(b"PK\x03\x04"), "{name} is not where it says");
        zip.seek(SeekFrom::Current(i64::from(u16_at(&head, 26)) + i64::from(u16_at(&head, 28))))?;
        let packed = zip.take(self.packed.into());
        Ok(match self.way {
            0 => Box::new(packed),
            8 => Box::new(DeflateDecoder::new(packed)),
            other => bail!("{name} is packed in a way Boite does not know ({other})"),
        })
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}
