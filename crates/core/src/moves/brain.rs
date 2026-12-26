//! The folder of a mochi on its way: a list of its files, each with its size and its print, and the files by print.
//!
//! What cannot go is refused before anything is sent, and by the machine it comes to before anything is written: a
//! path that leaves the folder or that its system cannot write, a file that is not the one of the list.

use crate::{
    disk,
    error::{Result, refuse},
    order,
};
use api::moves::Contents;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};
use unicode_normalization::UnicodeNormalization;

/// How much it may weigh, one file and all of them, and how many files and folders there may be, how deep.
pub const FILE: u64 = 1 << 20;
pub const WHOLE: u64 = 4 << 20;
pub const MOST: usize = 2_000;
const DEEP: usize = 12;
/// The characters of a path and the bytes of a name.
const PATH: usize = 240;
const NAME: usize = 255;
/// The longest path that the programs of Windows open.
const WINDOWS: usize = 259;
/// The files every mochi had before the others.
pub const PLAIN: [&str; 3] = ["AGENTS.md", "MEMORY.md", "memories-archive.md"];

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    v: u8,
    /// Each with its size and its print.
    pub files: Vec<(String, u64, String)>,
    pub folders: Vec<String>,
}

/// All of a folder, as it was read once.
pub struct Packed {
    pub manifest: Manifest,
    /// What the list is known by. It goes like a file.
    pub print: String,
    pub blobs: HashMap<String, Vec<u8>>,
}

pub fn print(bytes: &[u8]) -> String {
    crate::token::hash(bytes)
}

pub fn is_print(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Reads all of a folder for a machine that runs `os`: the strictest there is when nobody knows.
pub fn pack(folder: &Path, os: &str, who: &str) -> Result<Packed> {
    let mut manifest = Manifest { v: 1, files: vec![], folders: vec![] };
    if folder.exists() {
        walk(folder, "", &mut manifest)?;
    }
    if let Err(why) = manifest.check(os) {
        refuse!("The brain of {who} cannot go: {why}. Change it in {}, then move {who} again.", folder.display());
    }
    let mut blobs = HashMap::new();
    for (path, size, sha) in &mut manifest.files {
        let bytes = fs::read(folder.join(&*path))?;
        (*size, *sha) = (bytes.len() as u64, print(&bytes));
        blobs.insert(sha.clone(), bytes);
    }
    if let Err(why) = manifest.check(os) {
        refuse!("The brain of {who} changed while it was read: {why}. Move {who} again.");
    }
    let list = serde_json::to_vec(&manifest)?;
    let print = print(&list);
    blobs.insert(print.clone(), list);
    Ok(Packed { manifest, print, blobs })
}

/// Lists a folder, a file with an empty print yet. A link would lead out of it.
fn walk(folder: &Path, under: &str, all: &mut Manifest) -> Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
    order::by_key(&mut entries, |entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { refuse!("{} has no readable name", entry.path().display()) };
        let (path, kind) = (format!("{under}{name}"), entry.file_type()?);
        if kind.is_dir() {
            all.folders.push(path.clone());
            if path.split('/').count() < DEEP && all.folders.len() <= MOST {
                walk(&entry.path(), &format!("{path}/"), all)?;
            } else {
                refuse!("{} is in too many folders", entry.path().display());
            }
        } else if disk::is_part(name) {
            continue;
        } else if kind.is_file() {
            all.files.push((path, entry.metadata()?.len(), String::new()));
        } else {
            refuse!("{} is a link or something else that is no file: replace it with one", entry.path().display());
        }
    }
    Ok(())
}

impl Manifest {
    pub fn of(files: Vec<(String, u64, String)>) -> Self {
        Self { v: 1, files, folders: vec![] }
    }

    pub fn read(bytes: &[u8], os: &str) -> Result<Self> {
        let Ok(manifest) = serde_json::from_slice::<Self>(bytes) else {
            refuse!("bot.move.brain: its list is not one this machine reads; update Boite on both machines")
        };
        if manifest.v != 1 || !manifest.files.iter().all(|(.., sha)| is_print(sha)) {
            refuse!("bot.move.brain: its list is not one this machine reads; update Boite on both machines");
        }
        match manifest.check(os) {
            Ok(()) => Ok(manifest),
            Err(why) => refuse!("bot.move.brain: {why}"),
        }
    }

    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|(_, size, _)| size).sum()
    }

    /// Why a machine that runs `os` cannot have it, if it cannot.
    fn check(&self, os: &str) -> std::result::Result<(), String> {
        if self.files.len() > MOST || self.folders.len() > MOST {
            return Err(format!("it holds more than {MOST} files or folders"));
        }
        let paths = || self.folders.iter().chain(self.files.iter().map(|(path, ..)| path));
        if let Some((path, why)) = paths().find_map(|path| Some((path, unfit(path, os)?))) {
            return Err(format!("{path}: {why}"));
        }
        if let Some((path, ..)) = self.files.iter().find(|(_, size, _)| *size > FILE) {
            return Err(format!("{path} weighs more than the {} KB of one file", FILE >> 10));
        }
        if self.bytes() > WHOLE {
            let mut files: Vec<_> = self.files.iter().collect();
            order::by_key(&mut files, |(_, size, _)| Reverse(*size));
            let largest: Vec<_> =
                files.iter().take(3).map(|(path, size, _)| format!("{path} ({} KB)", size >> 10)).collect();
            return Err(format!("it weighs more than {} MB, most of it in {}", WHOLE >> 20, largest.join(", ")));
        }
        // What is one file for its system, or a file where another path has a folder.
        let fold = |path: &str| match os {
            "linux" => path.to_string(),
            // An accent is a letter or a mark after one, and both are the same name there.
            "macos" => path.nfc().collect::<String>().to_lowercase(),
            _ => path.to_lowercase(),
        };
        let mut files = HashSet::new();
        if let Some((path, ..)) = self.files.iter().find(|(path, ..)| !files.insert(fold(path))) {
            return Err(format!("{path} is there twice"));
        }
        let mut folders = HashMap::new();
        let holders = self.files.iter().filter_map(|(path, ..)| Some(path.rsplit_once('/')?.0));
        for own in self.folders.iter().map(String::as_str).chain(holders) {
            let ends = own.match_indices('/').map(|(at, _)| at).chain([own.len()]);
            for above in ends.map(|end| &own[..end]) {
                if files.contains(&fold(above)) || *folders.entry(fold(above)).or_insert(above) != above {
                    return Err(format!("{above} is there twice"));
                }
            }
        }
        Ok(())
    }

    /// What it holds, as a person reads it.
    pub fn contents(&self, open_items: usize) -> Contents {
        let mut skills = HashSet::new();
        let mut runs = HashSet::new();
        let (mut notebooks, mut others) = (0, 0);
        for (path, ..) in &self.files {
            match path.split('/').collect::<Vec<_>>()[..] {
                [name] if PLAIN.contains(&name) || name == "OPEN.md" || name == "domains.json" => {}
                ["notebooks", name] if name.ends_with(".md") => notebooks += 1,
                ["skills", name, "SKILL.md"] => drop(skills.insert(name.to_lowercase())),
                ["skills", name] if name.ends_with(".md") => {
                    skills.insert(name[..name.len() - 3].to_lowercase());
                }
                ["skills", ..] => {}
                ["runs", name, ..] => drop(runs.insert(name)),
                _ => others += 1,
            }
        }
        let (skills, runs) = (skills.len(), runs.len());
        Contents { files: self.files.len(), bytes: self.bytes(), notebooks, skills, open_items, runs, others }
    }

    /// The first path that is out of reach for the programs of Windows once it is in `folder`.
    fn too_far(&self, folder: &Path) -> Option<&str> {
        let long = |text: &str| text.encode_utf16().count();
        let room = WINDOWS.saturating_sub(long(&folder.to_string_lossy()) + 1);
        self.files.iter().map(|(path, ..)| path.as_str()).find(|path| long(path) > room)
    }

    /// Whether a Boite that knew no other files could take it.
    pub fn is_plain(&self) -> bool {
        self.files.iter().all(|(path, ..)| PLAIN.contains(&&**path))
    }
}

/// Why a system cannot write a path, or why nobody should.
fn unfit(path: &str, os: &str) -> Option<&'static str> {
    if path.contains('\\') || path.chars().any(char::is_control) {
        return Some("it holds a character no name should have");
    }
    if path.chars().count() > PATH || path.split('/').count() > DEEP {
        return Some("it is too long or too deep");
    }
    path.split('/').find_map(|name| match name {
        "" | "." | ".." => Some("it leaves its folder"),
        _ if name.len() > NAME => Some("a name in it is too long"),
        _ if os == "windows" && !is_for_windows(name) => Some("Windows cannot write that name"),
        _ => None,
    })
}

fn is_for_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_lowercase();
    let numbered =
        |kind| stem.strip_prefix(kind).is_some_and(|n: &str| n.chars().count() == 1 && "0123456789¹²³".contains(n));
    let is_device =
        ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&&*stem) || numbered("com") || numbered("lpt");
    !is_device && !name.ends_with(['.', ' ']) && !name.contains(['<', '>', ':', '"', '|', '?', '*'])
}

/// Writes all of it in a new folder. `blob` gives what a print stands for.
pub fn unpack(manifest: &Manifest, folder: &Path, blob: impl Fn(&str) -> Result<Vec<u8>>) -> Result<()> {
    if cfg!(windows)
        && let Some(path) = manifest.too_far(folder)
    {
        refuse!("bot.move.brain: {path} would have a path too long for Windows in {}", folder.display());
    }
    fs::create_dir_all(folder)?;
    for path in &manifest.folders {
        fs::create_dir_all(folder.join(path))?;
    }
    for (path, size, sha) in &manifest.files {
        let bytes = blob(sha)?;
        if bytes.len() as u64 != *size || print(&bytes) != *sha {
            refuse!("bot.move.brain: {path} is not the file its list names; move the mochi again");
        }
        let to = folder.join(path);
        fs::create_dir_all(to.parent().unwrap_or(folder))?;
        fs::write(to, bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(files: &[&str], folders: &[&str]) -> Manifest {
        let files = files.iter().map(|path| (path.to_string(), 1, print(path.as_bytes()))).collect();
        Manifest { v: 1, files, folders: folders.iter().map(ToString::to_string).collect() }
    }

    #[test]
    fn only_what_a_system_can_write_goes_to_it() {
        let cases = [
            ("notebooks/a.md", true, true),
            ("../a.md", false, false),
            ("/etc/passwd", false, false),
            ("a//b", false, false),
            ("a\\b", false, false),
            ("a\nb", false, false),
            ("C:/a", true, false),
            ("nul.txt", true, false),
            ("COM1", true, false),
            ("compact.md", true, true),
            ("a.", true, false),
            ("a/b/c/d/e/f/g/h/i/j/k/l", true, true),
            ("a/b/c/d/e/f/g/h/i/j/k/l/m", false, false),
        ];
        for (path, linux, windows) in cases {
            let is_fit = |os| list(&[path], &[]).check(os).is_ok();
            assert_eq!((is_fit("linux"), is_fit("windows")), (linux, windows), "{path}");
        }
    }

    #[test]
    fn two_paths_are_two_files() {
        let cases = [
            (list(&["a/b", "a/c"], &["a", "d"]), true, true),
            (list(&["a", "A"], &[]), true, false),
            (list(&["a/b", "A/c"], &[]), true, false),
            (list(&["a", "a/b"], &[]), false, false),
            (list(&["a"], &["a"]), false, false),
            (list(&["a", "a"], &[]), false, false),
        ];
        for (list, linux, windows) in cases {
            assert_eq!((list.check("linux").is_ok(), list.check("windows").is_ok()), (linux, windows), "{list:?}");
        }
    }

    #[test]
    fn what_cannot_go_is_named() {
        let accents = list(&["caf\u{e9}.md", "cafe\u{301}.md"], &[]);
        let is_fit = |os| accents.check(os).is_ok();
        assert_eq!((is_fit("linux"), is_fit("windows"), is_fit("macos")), (true, true, false));

        let mut heavy = list(&["a", "b", "c", "d", "e"], &[]);
        heavy.files.iter_mut().zip(850..).for_each(|(file, size)| file.1 = size << 10);
        let why = heavy.check("linux").unwrap_err();
        assert!(why.ends_with("most of it in e (854 KB), d (853 KB), c (852 KB)"), "{why}");

        heavy.files[1].1 = FILE + 1;
        assert_eq!(heavy.check("linux").unwrap_err(), "b weighs more than the 1024 KB of one file");

        let long = "a".repeat(200);
        assert_eq!(list(&["a.md", &long], &[]).too_far(Path::new(&"b".repeat(59))), Some(&*long));
        assert_eq!(list(&["a.md", &long], &[]).too_far(Path::new(&"b".repeat(58))), None);
    }

    #[test]
    fn a_list_is_read_as_it_was_written() {
        let all = list(&["MEMORY.md", "notebooks/shed.md", "skills/paint/SKILL.md", "skills/saw.md", "x.txt"], &["e"]);
        let text = serde_json::to_vec(&all).unwrap();
        assert!(text.starts_with(br#"{"v":1,"files":[["MEMORY.md",1,""#));
        assert_eq!(Manifest::read(&text, "windows").unwrap(), all);
        let found = all.contents(2);
        assert_eq!((found.notebooks, found.skills, found.others, found.open_items), (1, 2, 1, 2));
        assert!(!all.is_plain() && list(&["MEMORY.md"], &[]).is_plain());
        assert!(Manifest::read(br#"{"v":2,"files":[],"folders":[]}"#, "linux").is_err());
    }
}
