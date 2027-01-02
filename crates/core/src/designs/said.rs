//! What the owner said on a canvas. A folder of the project may come from anywhere, and agents write in it: a file that
//! says something is the owner's is not believed. The journal has a mark of each pin the owner wrote, which the next core
//! finds too.

use super::folder::Folder;
use crate::{App, error::Result, store::Document as _, token};
use api::{
    Time,
    designs::{Annotation, Author, Document},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Under a name for the folder of its design, and one for its words.
#[derive(Default, Serialize, Deserialize)]
struct Mark {}

impl crate::store::Document for Mark {
    const NAME: &'static str = "pin";
    type Id = String;
}

/// Says whose words a pin is, and marks those of the owner.
pub fn sign(app: &'static App, folder: &Folder, one: &mut Annotation, author: Author) -> Result<()> {
    one.author = Some(author);
    if author != Author::User {
        return Ok(());
    }
    let mark = mark(folder, one)?;
    app.write(|tx| Mark {}.put(tx, mark))
}

/// Leaves out that the owner said something, where only the file says so.
pub fn believe(app: &'static App, folder: &Folder, document: &mut Document) -> Result<()> {
    app.read(|view| {
        for one in document.annotations.iter_mut().filter(|one| one.author == Some(Author::User)) {
            if !Mark::is_there(view, mark(folder, one)?)? {
                one.author = None;
            }
        }
        Ok(())
    })
}

/// The design is gone, and what was said of it.
pub fn forget(app: &'static App, folder: &Folder) -> Result<()> {
    // Between its own name and the one that the letter after the slash makes.
    let marks = ['/', '0'].map(|end| format!("{}/{}{end}", Mark::NAME, name(&folder.path)));
    app.write(|tx| tx.execute("DELETE FROM documents WHERE id > ?1 AND id < ?2", marks).map(drop))
}

/// What a pin says, whoever settled it since.
pub fn words(one: &Annotation) -> Annotation {
    Annotation { author: None, resolved: None, created_at: Time::default(), ..one.clone() }
}

fn mark(folder: &Folder, one: &Annotation) -> Result<String> {
    Ok(format!("{}/{}", name(&folder.path), token::hex(Sha256::digest(serde_json::to_vec(&words(one))?))))
}

fn name(folder: &Path) -> String {
    token::hex(Sha256::digest(folder.as_os_str().as_encoded_bytes()))
}
