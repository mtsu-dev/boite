//! A file on its way into the data folder: whole, named after its bytes, and never changed again.

use super::{Stored, folder, holds::await_prompt, incoming, limits, picture::outline};
use crate::{
    App,
    error::{Result, refuse},
    token,
};
use api::messages::Attachment;
use base64::prelude::{BASE64_STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};

/// Keeps a file that came whole.
pub(super) fn store(app: &'static App, file: &Attachment) -> Result<Stored> {
    let Ok(bytes) = BASE64_STANDARD.decode(&file.data) else {
        refuse!("{}: expected the bytes of the file in base64", limits::label(file, 0));
    };
    write(app, &bytes, file.name.as_deref().unwrap_or_default(), &file.mime_type)
}

pub fn write(app: &'static App, bytes: &[u8], name: &str, mime_type: &str) -> Result<Stored> {
    let draft = incoming::draft(app)?;
    fs::write(&draft, bytes)?;
    let kept = keep(app, &draft, Sha256::digest(bytes).into(), name, mime_type);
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
            refuse!("{name} is over the {} MB a file may weigh.", most >> 20);
        }
        keep(app, &draft, hash(&draft)?, name, mime_type)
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
    let shared = hash(&draft).map_err(Into::into).and_then(|hash| keep(app, &draft, hash, name, mime_type));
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

/// Gives a complete file its place, unless the same bytes have one.
pub(super) fn keep(app: &'static App, draft: &Path, hash: [u8; 32], name: &str, mime_type: &str) -> Result<Stored> {
    let id = id(hash);
    let known = app.read(|view| Stored::find(view, &id))?;
    let file = match known {
        Some(file) => file,
        None => Stored { id, name: on_disk(name), outline: outline(draft, mime_type)? },
    };
    app.write(|tx| {
        if !file.is_whole(app) {
            let (path, folder) = (file.path(app), folder(app, &file.id));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder)?;
            fs::rename(draft, &path)?;
            // An agent that changes it would change what was said.
            let mut access = fs::metadata(&path)?.permissions();
            access.set_readonly(true);
            fs::set_permissions(&path, access)?;
        }
        let sql = "INSERT INTO files (id, name, outline) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING";
        tx.execute(sql, (&file.id, &file.name, serde_json::to_string(&file.outline)?))?;
        await_prompt(tx, &file.id)
    })?;
    Ok(file)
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
