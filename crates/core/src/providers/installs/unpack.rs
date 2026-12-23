//! Takes the files of a release out of its archive.
//!
//! An archive is a stranger's. Nothing it says decides what is written: only the files that the agent's own file lists
//! are, under the paths it lists, and each must be a plain file of exactly the announced size.

use super::super::file::{Format, InstallFile};
use anyhow::{Context, Result, bail, ensure};
use flate2::read::{DeflateDecoder, GzDecoder};
use std::{
    fs::{self, File},
    io::{self, BufReader, Cursor, Read, Seek, SeekFrom},
    path::Path,
};

/// How much an archive may hold besides what is asked of it.
const SPARE: u64 = 256 << 20;

pub fn unpack(archive: &Path, format: Format, files: &[InstallFile], into: &Path) -> Result<()> {
    let mut missing: Vec<&InstallFile> = files.iter().collect();
    match format {
        Format::Binary => {
            let file = missing.pop().context("it lists no file")?;
            ensure!(fs::metadata(archive)?.len() == file.bytes, "{} has not the announced size", file.path);
            let to = into.join(&file.path);
            fs::create_dir_all(to.parent().unwrap_or(into))?;
            fs::rename(archive, &to)?;
            host::make_program(&to)?;
        }
        Format::Zip => unzip(BufReader::new(File::open(archive)?), &mut missing, into)?,
        Format::Tgz => {
            let whole = files.iter().map(|file| file.bytes).sum::<u64>() + SPARE;
            untar(GzDecoder::new(BufReader::new(File::open(archive)?)).take(whole), &mut missing, into)?;
        }
    }
    match missing.first() {
        Some(file) => bail!("it does not hold {}", file.path),
        None => Ok(()),
    }
}

/// `size` is what the archive says of the file that `from` starts with.
fn write(from: impl Read, size: u64, file: &InstallFile, into: &Path) -> Result<()> {
    let path = into.join(&file.path);
    fs::create_dir_all(path.parent().unwrap_or(into))?;
    ensure!(size == file.bytes, "{} has not the announced size", file.path);
    // One byte more than announced is enough to know.
    let mut to = File::create_new(&path)?;
    let written = io::copy(&mut from.take(size + 1), &mut to)?;
    ensure!(written == size, "{} has not the announced size", file.path);
    // A release that a power cut emptied would still have the name of a whole one.
    to.sync_all()?;
    host::make_program(&path)?;
    Ok(())
}

fn wanted<'a>(missing: &mut Vec<&'a InstallFile>, name: &[u8]) -> Option<&'a InstallFile> {
    let at = missing.iter().position(|file| file.path.as_bytes() == name)?;
    Some(missing.swap_remove(at))
}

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
    let end = tail.windows(END).rposition(|bytes| bytes.starts_with(b"PK\x05\x06")).context("it is not a zip")?;
    let (count, size, start) = (u16_at(&tail, end + 10), u32_at(&tail, end + 12), u32_at(&tail, end + 16));
    ensure!(u64::from(start) + u64::from(size) <= length, "its list is not where it says");
    let mut list = vec![0; size as usize];
    zip.seek(SeekFrom::Start(start.into()))?;
    zip.read_exact(&mut list)?;

    let (mut at, mut entries) = (0, vec![]);
    for _ in 0..count {
        ensure!(list[at..].len() >= 46 && list[at..].starts_with(b"PK\x01\x02"), "its list is broken");
        let [name, extra, comment] = [28, 30, 32].map(|field| usize::from(u16_at(&list, at + field)));
        let entry = at;
        at += 46 + name + extra + comment;
        ensure!(at <= list.len(), "its list is broken");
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

fn unzip(mut zip: impl Read + Seek, missing: &mut Vec<&InstallFile>, into: &Path) -> Result<()> {
    for entry in list(&mut zip)? {
        let Some(file) = wanted(missing, &entry.name) else { continue };
        write(entry.open(&mut zip)?, entry.size.into(), file, into)?;
    }
    Ok(())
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

/// The files of a small zip with their names, when all of them together are at `most` so long.
pub fn read(zip: &[u8], most: u64) -> Result<Vec<(String, Vec<u8>)>> {
    let (mut zip, mut files, mut left) = (Cursor::new(zip), vec![], most);
    for entry in list(&mut zip)?.into_iter().filter(|entry| !entry.name.ends_with(b"/")) {
        let mut file = vec![];
        entry.open(&mut zip)?.take(left + 1).read_to_end(&mut file)?;
        left = left.checked_sub(file.len() as u64).with_context(|| format!("it holds more than {most} bytes"))?;
        files.push((String::from_utf8_lossy(&entry.name).into_owned(), file));
    }
    Ok(files)
}

/// A tar is a block of 512 bytes about each file, then the file, filled up to whole blocks.
fn untar(mut tar: impl Read, missing: &mut Vec<&InstallFile>, into: &Path) -> Result<()> {
    let mut head = [0; 512];
    while !missing.is_empty() {
        tar.read_exact(&mut head).context("it ends too early")?;
        if head.iter().all(|byte| *byte == 0) {
            break;
        }
        let text = |from: usize, to: usize| head[from..to].split(|byte| *byte == 0).next().unwrap_or_default();
        let size = str::from_utf8(text(124, 136))?.trim();
        let size = if size.is_empty() { 0 } else { u64::from_str_radix(size, 8)? };
        let name =
            if text(345, 500).is_empty() { text(0, 100).into() } else { [text(345, 500), text(0, 100)].join(&b'/') };
        let mut body = tar.by_ref().take(size.next_multiple_of(512));
        if let Some(file) = wanted(missing, &name) {
            ensure!(matches!(head[156], b'0' | 0), "{} is not a plain file", file.path);
            write(body.by_ref().take(size), size, file, into)?;
        }
        io::copy(&mut body, &mut io::sink())?;
    }
    Ok(())
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}
