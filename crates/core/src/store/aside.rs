//! What the journal remembers and nobody can read any more: a torn document, or one that was written again by hand. Its
//! default stands in for it, or one would keep the whole core from starting. What was there is kept to the byte in a
//! file of its own, beside the journal, for whoever can put it right.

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
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const FOLDER: &str = "unreadable";

/// Keeps what the document `id` of the journal in `dir` was. It is read again and again until somebody writes it anew,
/// and is kept and told of once.
pub(super) fn keep(dir: &Path, id: &str, was: &[u8], why: &serde_json::Error) -> Result<()> {
    let plain = |letter: char| if letter.is_ascii_alphanumeric() || "-_".contains(letter) { letter } else { '.' };
    let name = id.chars().map(plain).collect::<String>();
    let path = dir.join(FOLDER).join(format!("{name}-{}.json", &token::hash(was)[..8]));
    static ALONE: Mutex<()> = Mutex::new(());
    let _alone = ALONE.lock();
    if path.exists() {
        return Ok(());
    }
    host::private_folder(&dir.join(FOLDER))?;
    // Its default may be written over it next.
    write_lasting_private(&path, was)?;
    log!(
        Error,
        "the document {id} cannot be read, so its default stands in for it: {why}. It is kept in {}",
        path.display()
    );
    Ok(())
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
    let en = format!(
        "Boite uses its default values for it. Look over your settings, and change one to save them again. What was there is kept as it was in {0}. For as long as that folder is there, Boite deletes no old conversation or worktree by itself. Delete it once your settings are right.",
        folder.display()
    );
    let fr = format!(
        "Boite utilise ses valeurs par défaut à la place. Vérifiez vos réglages, et changez-en un pour les enregistrer de nouveau. Ce qui s'y trouvait est conservé tel quel dans {0}. Tant que ce dossier est là, Boite ne supprime de lui-même aucune ancienne conversation ni aucun ancien worktree. Supprimez-le une fois vos réglages corrects.",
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
