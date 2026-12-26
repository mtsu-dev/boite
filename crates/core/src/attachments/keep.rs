//! A file on its way into the data folder: whole, and never changed again.

use super::{Stored, folder, holds::await_prompt, incoming, is_named, limits, picture::outline};
use crate::{
    App,
    error::{Result, refuse},
    store::Tx,
    token,
};
use api::{attachments::LARGEST, messages::Attachment};
use base64::prelude::{BASE64_STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

/// Keeps a file that came whole.
pub(super) fn store(app: &'static App, file: &Attachment) -> Result<Stored> {
    write(app, &decoded(file)?, file.name.as_deref().unwrap_or_default(), &file.mime_type)
}

fn decoded(file: &Attachment) -> Result<Vec<u8>> {
    match BASE64_STANDARD.decode(&file.data) {
        Ok(bytes) => Ok(bytes),
        Err(_) => refuse!("{}: expected the bytes of the file in base64", limits::label(file, 0)),
    }
}

pub fn write(app: &'static App, bytes: &[u8], name: &str, mime_type: &str) -> Result<Stored> {
    let draft = incoming::draft(app)?;
    fs::write(&draft, bytes)?;
    let kept = keep(app, &draft, id(Sha256::digest(bytes).into()), name, mime_type);
    let _ = fs::remove_file(&draft);
    kept
}

/// Keeps a file of this machine as it is now, if it weighs `most` bytes at the most.
pub fn copy(app: &'static App, from: &Path, name: &str, mime_type: &str, most: u64) -> Result<Stored> {
    let draft = incoming::draft(app)?;
    let copied = (|| {
        // The system shares the blocks of the two files where it can.
        let mut copy = fs::File::create_new(&draft)?;
        if io::copy(&mut fs::File::open(from)?.take(most + 1), &mut copy)? > most {
            refuse!(
                { "says": "file-large", "name": name, "max": most >> 20 },
                "{name} is over the {} MB a file may weigh.",
                most >> 20
            );
        }
        keep(app, &draft, id(hash(&draft)?), name, mime_type)
    })();
    let _ = fs::remove_file(&draft);
    copied
}

/// The same for a file that nobody changes any more. It takes no room of its own where the disk allows that.
pub fn share(app: &'static App, from: &Path, name: &str, mime_type: &str, most: u64) -> Result<Stored> {
    let draft = incoming::draft(app)?;
    if fs::metadata(from)?.len() > most || fs::hard_link(from, &draft).is_err() {
        return copy(app, from, name, mime_type, most);
    }
    let shared = hash(&draft).map_err(Into::into).and_then(|hash| keep(app, &draft, id(hash), name, mime_type));
    let _ = fs::remove_file(&draft);
    shared
}

fn hash(file: &Path) -> io::Result<[u8; 32]> {
    let (mut file, mut hash) = (fs::File::open(file)?, Sha256::new());
    let mut piece = vec![0; 1 << 20];
    while let read @ 1.. = file.read(&mut piece)? {
        hash.update(&piece[..read]);
    }
    Ok(hash.finalize().into())
}

/// Gives a complete file its place, unless its id has one.
pub(super) fn keep(app: &'static App, draft: &Path, id: String, name: &str, mime_type: &str) -> Result<Stored> {
    let known = app.read(|view| Stored::find(view, &id))?;
    let file = match known {
        Some(file) => file,
        None => Stored { id, name: on_disk(name), outline: outline(draft, mime_type)? },
    };
    app.write(|tx| place(tx, &file, draft))?;
    Ok(file)
}

fn place(tx: &mut Tx, file: &Stored, draft: &Path) -> Result<()> {
    let (path, folder) = (file.path(tx.app), folder(tx.app, &file.id));
    if !file.is_whole(tx.app) || is_changed(file, &path, draft)? {
        fs::create_dir_all(&folder)?;
        // What an agent made of it stays beside it.
        if path.exists() {
            fs::rename(&path, folder.join(format!("{}-{}", token::id::<16>("changed-"), file.name)))?;
        }
        fs::rename(draft, &path)?;
        // An agent that changes it would change what was said.
        let mut access = fs::metadata(&path)?.permissions();
        access.set_readonly(true);
        fs::set_permissions(&path, access)?;
    }
    let sql = "INSERT INTO files (id, name, outline) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING";
    tx.execute(sql, (&file.id, &file.name, serde_json::to_string(&file.outline)?))?;
    await_prompt(tx, &file.id)
}

/// Whether a file is another one under the same length. One that comes in pieces has an id of its own each time.
fn is_changed(file: &Stored, path: &Path, draft: &Path) -> Result<bool> {
    Ok(file.bytes() <= LARGEST && fs::read(path)? != fs::read(draft)?)
}

/// Keeps the files of a prompt that were only in memory, in the change that says it: from here on, all of them are named.
pub fn place_all(tx: &mut Tx, files: &mut [Attachment]) -> Result<()> {
    for file in files.iter_mut().filter(|file| !is_named(&file.data)) {
        let (bytes, draft) = (decoded(file)?, incoming::draft(tx.app)?);
        fs::write(&draft, &bytes)?;
        let (id, name) = (id(Sha256::digest(&bytes).into()), on_disk(file.name.as_deref().unwrap_or_default()));
        let kept = Stored { id, name, outline: outline(&draft, &file.mime_type)? };
        let kept = Stored::find(tx, &kept.id)?.unwrap_or(kept);
        let placed = place(tx, &kept, &draft);
        let _ = fs::remove_file(&draft);
        placed?;
        file.data = kept.name();
    }
    Ok(())
}

/// One that comes in pieces has its name before its bytes.
pub(super) fn new_id() -> String {
    id(Sha256::digest(token::new()).into())
}

/// The start of a hash in the shape of a random UUID, which is what the clients take for the name of a file.
fn id(hash: [u8; 32]) -> String {
    let mut hex = token::hex(&hash[..16]);
    hex.replace_range(12..13, "4");
    hex.replace_range(16..17, ["8", "9", "a", "b"][usize::from(hash[8] % 4)]);
    [&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-")
}

/// A name that every system takes, with the end of the one that was given: its extension says how to open it.
fn on_disk(name: &str) -> String {
    let safe = |letter: char| letter.is_alphanumeric() || "._ -".contains(letter);
    let letters = name.chars().map(|letter| if safe(letter) { letter } else { '_' }).collect::<Vec<_>>();
    let end = letters[letters.len().saturating_sub(72)..].iter().collect::<String>();
    // Some names are devices on Windows, and one that starts with a dash is an option.
    format!("file-{}", end.trim_end_matches(['.', ' ']))
}
