//! The folder of a mochi: `AGENTS.md`, how it works, and `MEMORY.md`, what it knows, which every session begins with.
//!
//! The files are the truth. A person edits them as they are, and so does the mochi: whoever saves one says which it
//! read.

use super::{
    Household, Mochi, all, called, household, notes, pass, put_household, root, schedule,
    words::{line, text},
};
use crate::{
    disk,
    error::{Result, refuse},
    store::Tx,
    threads,
    token::hash,
};
use api::{
    MochiId,
    mochis::{Brain, Root, RootParams, SaveBrainParams},
    notebooks::NoteParams,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const INSTRUCTIONS: &str = "AGENTS.md";
pub const MEMORY: &str = "MEMORY.md";
/// What left its memory or its open list.
pub const ARCHIVE: &str = "memories-archive.md";
pub const FIRST_INSTRUCTIONS: &str = "# Individual brain\n\nKeep reusable procedures in skills/. Durable facts go to MEMORY.md through boite mochi remember.\n";
/// How the archive begins.
pub const OLDER: &str = "# Older notes\n\nWhat left this mochi's memory and open list, dated. Read it when it matters; nothing here is sent by itself.\n\n";
/// What a session begins with of its memory: a longer one would be cut.
pub const LONGEST_MEMORY: usize = 16_000;

/// Where the folder of a new one goes. A person sees the names in a folder they chose.
pub fn place(tx: &Tx, id: MochiId, name: &str) -> Result<PathBuf> {
    let Root { path, custom } = root(tx, tx.app)?;
    if !custom {
        return Ok(Path::new(&path).join(id.to_string()).join("brain"));
    }
    let taken: Vec<PathBuf> = all(tx)?.into_iter().map(|mochi| mochi.brain).collect();
    Ok(named(Path::new(&path), name, &taken))
}

fn named(root: &Path, name: &str, taken: &[PathBuf]) -> PathBuf {
    let name = name.to_lowercase();
    let letters = name.chars().map(|letter| if letter.is_alphanumeric() { letter } else { '-' });
    let slug = letters.collect::<String>().split('-').filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-");
    let slug = if slug.is_empty() { "agent".into() } else { slug };
    let nth = |n: u32| root.join(if n == 1 { slug.clone() } else { format!("{slug}-{n}") });
    (1..).map(nth).find(|path| !taken.contains(path) && is_empty(path)).unwrap_or_else(|| root.join(&slug))
}

fn is_empty(folder: &Path) -> bool {
    fs::read_dir(folder).map_or(true, |mut files| files.next().is_none())
}

pub fn create(folder: &Path) -> Result<()> {
    fs::create_dir_all(folder.join("skills"))?;
    for (name, text) in [(INSTRUCTIONS, FIRST_INSTRUCTIONS), (MEMORY, "")] {
        if !folder.join(name).exists() {
            disk::write_whole(&folder.join(name), text)?;
        }
    }
    Ok(())
}

/// How far above one of its files the folder of a mochi may be: that of a routine is two folders down.
const DEEP: usize = 3;

/// The text of a file, if there is one. A link in the folder of a mochi, or in its place, may lead to what another one
/// knows, and whoever reads a pipe waits for what may never come. What holds the folder of all of them is where a person
/// put it.
pub fn held(path: &Path) -> Result<Option<String>> {
    let shown = path.display();
    let own = path.ancestors().skip(1).take(DEEP).position(|at| at.join(INSTRUCTIONS).exists());
    let deep = own.map_or(DEEP, |own| own + 2);
    for at in path.ancestors().take(1 + deep) {
        let Ok(about) = fs::symlink_metadata(at) else { continue };
        if about.is_symlink() && at == path {
            refuse!("{shown}: refused, it is a symbolic link; put the file itself in its place");
        } else if about.is_symlink() {
            let folder = at.display();
            refuse!("{shown}: refused, its folder {folder} is a symbolic link; put the folder itself in its place");
        } else if at == path && !about.is_file() {
            refuse!("{shown}: refused, it is not a regular file");
        }
    }
    match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        // Another program may write in it with letters of its own, and the mochi is to go on.
        read => Ok(Some(String::from_utf8_lossy(&read?).into_owned())),
    }
}

/// The text of a file, which is empty when there is none.
pub fn file(path: &Path) -> Result<String> {
    Ok(held(path)?.unwrap_or_default())
}

pub fn read(folder: &Path) -> Result<Brain> {
    let (instructions, memory) = (file(&folder.join(INSTRUCTIONS))?, file(&folder.join(MEMORY))?);
    let revision = hash(serde_json::to_string(&[&instructions, &memory])?);
    Ok(Brain { path: folder.to_string_lossy().into_owned(), instructions, memory, revision })
}

pub fn save(tx: &mut Tx, asked: SaveBrainParams) -> Result<Brain> {
    let mochi = tx.get::<Mochi>(asked.agent_id)?;
    if read(&mochi.brain)?.revision != asked.expected_revision {
        refuse!({ "says": "brain-revised" }, "brain revision changed; reload before saving");
    }
    let (instructions, memory) =
        (text("instructions", &asked.instructions, 32_000, false)?, text("memory", &asked.memory, 64_000, false)?);
    write(tx, &mochi, INSTRUCTIONS, &instructions)?;
    write(tx, &mochi, MEMORY, &memory)?;
    read(&mochi.brain)
}

/// Replaces one of its files whole. Whoever shows it reads it again.
pub fn write(tx: &mut Tx, mochi: &Mochi, name: &str, text: &str) -> Result<()> {
    held(&mochi.brain.join(name))?;
    disk::write_whole(&mochi.brain.join(name), text)?;
    tx.mochis_changed();
    pass::wrote(tx, mochi, name, text)
}

pub fn note(tx: &mut Tx, asked: NoteParams) -> Result<Brain> {
    let mochi = called(tx, asked.who)?;
    let line = dated(&asked.text)?;
    let Brain { memory, .. } = read(&mochi.brain)?;
    let noted = notes::placed(&memory, &line, &asked.place, MEMORY, "boite mochi memory")?;
    if noted.chars().count() > LONGEST_MEMORY {
        let (path, long) = (mochi.brain.join(MEMORY), memory.chars().count());
        refuse!(
            "MEMORY.md holds {long} of {LONGEST_MEMORY} characters: note this in the notebook of its subject instead (boite mochi remember --domain <name> <fact>; boite mochi memory lists your notebooks), or move the detail of one domain from {} into its notebook and leave one line pointing to it",
            path.display()
        );
    }
    write(tx, &mochi, MEMORY, &noted)?;
    read(&mochi.brain)
}

/// Keeps lines that leave a file, at the end of the archive.
pub fn put_away(tx: &mut Tx, mochi: &Mochi, lines: &[String]) -> Result<PathBuf> {
    let path = mochi.brain.join(ARCHIVE);
    write(tx, mochi, ARCHIVE, &with_older(&file(&path)?, lines))?;
    Ok(path)
}

/// The archive with more lines at its end.
pub fn with_older(before: &str, lines: &[String]) -> String {
    let gap = if before.is_empty() || before.ends_with('\n') { "" } else { "\n" };
    let before = if before.is_empty() { OLDER } else { before };
    format!("{before}{gap}{}\n", lines.join("\n"))
}

/// A note on one line, with its day.
pub fn dated(note: &str) -> Result<String> {
    let note = text("text", note, 1_000, true)?;
    Ok(format!("- {} {}", schedule::today(), line(&note)))
}

/// Every folder goes to another one, or none does.
pub fn move_all(tx: &mut Tx, asked: RootParams) -> Result<Root> {
    let to = asked.path.as_deref().map(|path| chosen(tx, path)).transpose()?;
    let (before, mochis) = (household(tx)?, all(tx)?);
    if before.root == to {
        return root(tx, tx.app);
    }
    let passes = tx.one::<i64>("SELECT 1 FROM passes LIMIT 1", [])?.is_some();
    if passes || mochis.iter().any(|mochi| threads::is_busy(tx, mochi.thread()).unwrap_or(true)) {
        refuse!({ "says": "brains-at-work" }, "agents are at work; move their brains once they finish");
    }
    put_household(tx, &Household { root: to.clone(), ..before })?;
    let mut moves: Vec<(PathBuf, PathBuf)> = vec![];
    for mut mochi in mochis {
        let new = match &to {
            Some(root) => named(root, mochi.name(), &moves.iter().map(|(_, to)| to.clone()).collect::<Vec<_>>()),
            None => place(tx, mochi.profile.id, mochi.name())?,
        };
        if !is_empty(&new) {
            refuse!("path: {} already holds files; empty it or choose another folder", new.display());
        }
        let old = std::mem::replace(&mut mochi.brain, new.clone());
        tx.put(&mochi)?;
        if old.exists() {
            moves.push((old, new));
        }
    }
    for (done, (from, new)) in moves.iter().enumerate() {
        if let Err(error) = go(from, new) {
            for (from, new) in moves[..done].iter().rev() {
                go(new, from)?;
            }
            refuse!("path: moving the brains failed and was undone: {error}");
        }
    }
    root(tx, tx.app)
}

/// A folder that a person chose for them, which holds nothing of this core.
fn chosen(tx: &Tx, path: &str) -> Result<PathBuf> {
    if !Path::new(path).is_absolute() {
        refuse!("path: expected an absolute folder, got {path}");
    }
    if let Err(error) = fs::create_dir_all(path) {
        refuse!("path: cannot create {path}: {error}");
    }
    let (folder, data) = (host::real(path)?, host::real(&tx.app.dir)?);
    if folder.starts_with(&data) || data.starts_with(&folder) {
        refuse!("path: {} holds the core's own data; choose a folder of its own", folder.display());
    }
    Ok(folder)
}

/// Files go by copy to another disk, and the old ones leave once all of them are there.
fn go(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(above) = to.parent() {
        fs::create_dir_all(above)?;
    }
    if to.exists() {
        fs::remove_dir(to)?;
    }
    match fs::rename(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            disk::copy_folder(from, to)?;
            fs::remove_dir_all(from)
        }
        moved => moved,
    }
}
