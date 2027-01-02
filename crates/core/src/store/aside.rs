//! What the journal remembers and nobody can read any more: a torn document, or one that was written again by hand. Its
//! default stands in for it, or one would keep the whole core from starting. What was there is kept to the byte in a
//! file of its own, beside the journal, for whoever can put it right.

use super::Db;
use crate::{
    announcements,
    disk::write_lasting_private,
    error::{Result, log},
    token,
};
use api::{ThreadId, Time, announcements::Announcement};
use parking_lot::Mutex;
use std::{
    fs, io,
    mem::take,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const FOLDER: &str = "unreadable";
/// The letters of a document in the name of its file. It can be a whole path, longer than a name may be.
const NAME: usize = 200;

/// How many of them a person is told the names of.
const NAMED: usize = 3;

/// Those that are in a file now, by the folder of their journal. The [next change](let_go) takes their rows.
static KEPT: Mutex<Vec<(PathBuf, String, Vec<u8>)>> = Mutex::new(vec![]);

/// Keeps what the document `id` of the journal in `dir` was. It is read again and again until somebody writes it anew,
/// and is kept and told of once.
pub(super) fn keep(dir: &Path, id: &str, was: &[u8], why: &serde_json::Error) -> Result<()> {
    let path = dir.join(FOLDER).join(format!("{}{}.json", named(id), &token::hash([id.as_bytes(), was].concat())[..8]));
    let mut kept = KEPT.lock();
    if !path.exists() {
        host::private_folder(&dir.join(FOLDER))?;
        // Its default may be written over it next.
        write_lasting_private(&path, was)?;
        log!(
            Error,
            "the document {id} cannot be read, so its default stands in for it: {why}. It is kept in {}",
            path.display()
        );
    }
    // One that is whole is of another Boite, which reads it once it is back.
    let one = (dir.to_path_buf(), id.to_string(), was.to_vec());
    if !why.is_data() && !kept.contains(&one) {
        kept.push(one);
    }
    Ok(())
}

/// How the name of the file of a document begins.
fn named(id: &str) -> String {
    let plain = |letter: char| if letter.is_ascii_alphanumeric() || "-_".contains(letter) { letter } else { '.' };
    id.chars().take(NAME).map(plain).chain(['-']).collect()
}

/// Takes the rows of those that are in a file, in the change that is about to be committed: nobody would find them there
/// again once a person is done with that file, and deleted it.
pub(super) fn let_go(db: &Db) -> Result<()> {
    let mut kept = KEPT.lock();
    if kept.is_empty() {
        return Ok(());
    }
    let (ours, others) = take(&mut *kept).into_iter().partition(|(dir, ..)| dir == db.dir());
    *kept = others;
    for (_, id, was) in ours {
        db.0.execute("DELETE FROM documents WHERE id = ?1 AND CAST(data AS BLOB) = ?2", (id, was))?;
    }
    Ok(())
}

/// Where the document `id` is, if its default stands in for it.
pub(super) fn lost(dir: &Path, id: &str) -> Option<PathBuf> {
    let begins = named(id);
    let is_it = |path: &Path| {
        let name = path.file_stem().and_then(|name| name.to_str()?.strip_prefix(&begins));
        name.is_some_and(|hash| hash.len() == 8 && !hash.contains('-'))
    };
    kept(dir).into_iter().find(|path| is_it(path))
}

/// A conversation that goes for good takes along what was kept of it.
pub fn forget(dir: &Path, thread: ThreadId) -> io::Result<()> {
    let of = thread.to_string();
    kept(dir).into_iter().filter(|path| path.to_string_lossy().contains(&of)).try_for_each(fs::remove_file)
}

fn kept(dir: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(dir.join(FOLDER)).into_iter().flatten().flatten().map(|it| it.path());
    // A write that was cut left another.
    let mut all: Vec<_> = all.filter(|path| path.extension().is_some_and(|it| it == "json")).collect();
    all.sort();
    all
}

/// Whether the core goes by defaults where a person may have chosen otherwise. It erases nothing old by itself then: who
/// kept everything would lose it to the thirty days of everybody.
pub(super) fn is_any(dir: &Path) -> bool {
    !kept(dir).is_empty()
}

/// What a person is told for as long as some of it is there.
pub fn notice(dir: &Path) -> Option<Announcement> {
    let all = kept(dir);
    let last = all.iter().filter_map(|path| path.metadata().ok()?.modified().ok()).max()?;
    let folder = dir.join(FOLDER);
    let names = all.iter().filter_map(|path| path.file_name()).map(|name| name.to_string_lossy());
    let mut names = names.take(NAMED).collect::<Vec<_>>().join(", ");
    if all.len() > NAMED {
        names += &format!(", +{}", all.len() - NAMED);
    }
    let en = format!(
        "Boite uses its default values for it. Look over your settings, and change one to save them again. What was there is kept as it was in {0} ({names}). For as long as that folder is there, Boite deletes no old conversation or worktree by itself. Delete it once your settings are right.",
        folder.display()
    );
    let fr = format!(
        "Boite utilise ses valeurs par défaut à la place. Vérifiez vos réglages, et changez-en un pour les enregistrer de nouveau. Ce qui s'y trouvait est conservé tel quel dans {0} ({names}). Tant que ce dossier est là, Boite ne supprime de lui-même aucune ancienne conversation ni aucun ancien worktree. Supprimez-le une fois vos réglages corrects.",
        folder.display()
    );
    // Another one is news again.
    let id = format!("unreadable-{}", &token::hash(format!("{all:?}"))[..8]);
    let titles =
        ["Some of what Boite had saved cannot be read", "Une partie de ce que Boite avait enregistré est illisible"];
    Some(announcements::local(
        &id,
        Time(last.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64),
        titles,
        [en, fr],
    ))
}
