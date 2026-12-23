//! The conversations that the old Boite packed. They are read where they are, under one more name: nothing is copied
//! where the disk allows that, and nothing is taken from it. Each comes once: what a person erases here stays away.

use super::{
    Old,
    marks::{came, is_new},
};
use crate::{
    error::Result,
    transcripts::{self, About, Session},
};
use rusqlite::{Connection, OpenFlags, Params, Row};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

const PACKED: &str = "
    SELECT id, title, project_path, provider, model, created_at, updated_at, deleted_at, compacted_at, images_erased_at
    FROM threads WHERE erased_at IS NULL AND EXISTS (SELECT 1 FROM sessions WHERE thread_id = threads.id)";
const SESSIONS: &str = "SELECT id, file, records, first_at FROM sessions WHERE thread_id = ?1";
const FAILURES: &str = "SELECT session_id, line, at, kind, tool, text FROM failures WHERE thread_id = ?1";
/// Images and other files, each in a folder with the first letters of its name.
const FILES: &str = "
    SELECT 'blobs/' || substr(sha256, 1, 2) || '/' || sha256 || '.' || ext
    FROM blob_refs JOIN blobs USING (sha256) WHERE thread_id = ?1";

impl Old {
    /// Brings in those that never came.
    pub(super) fn archive(&self) -> Result<()> {
        let index = self.folder.join("transcripts/index.db");
        if !index.is_file() {
            return Ok(());
        }
        self.packs(&index).or_else(|error| self.stays("what was packed", error.into_anyhow()))
    }

    fn packs(&self, index: &Path) -> Result<()> {
        let db = Connection::open_with_flags(index, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        for (id, about) in all(&db, PACKED, [], about)? {
            // What no conversation named begins with a word of its own there.
            let name = id.replace(':', "-");
            let mark = format!("packed:{name}");
            if self.app.read(|view| came(view, &mark))?.is_some() {
                continue;
            }
            match self.pack(&db, &id, &name, about) {
                Ok(()) => drop(self.app.write(|tx| is_new(tx, &mark))?),
                Err(error) => self.stays(format!("what was packed of {id}"), error.into_anyhow())?,
            }
        }
        Ok(())
    }

    fn pack(&self, db: &Connection, id: &str, name: &str, about: About) -> Result<()> {
        let folder = self.app.dir.join("packed").join(name);
        // This core has packed more of it since, and knows of both.
        if folder.join(transcripts::ABOUT).exists() {
            return Ok(());
        }
        let there = self.folder.join("transcripts");
        let sessions = all(db, SESSIONS, [id], |row| {
            let (file, first_at) = (PathBuf::from(row.get::<_, String>(1)?.replace('\\', "/")), row.get(3)?);
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            Ok((file, Session { id: row.get(0)?, file: name, records: row.get::<_, i64>(2)?.unsigned_abs(), first_at }))
        })?;
        for (file, session) in &sessions {
            self.share(&there.join(file), &folder.join(&session.file))?;
        }
        for file in all(db, FILES, [id], |row| row.get::<_, String>(0))? {
            let file = there.join(file);
            self.share(&file, &folder.join("files").join(file.file_name().unwrap_or_default()))?;
        }
        let failures = all(db, FAILURES, [id], |row| {
            Ok(api::transcripts::Failure {
                thread_id: name.into(),
                session_id: row.get(0)?,
                line: row.get::<_, i64>(1)?.unsigned_abs(),
                at: row.get(2)?,
                kind: row.get(3)?,
                tool: row.get(4)?,
                text: row.get(5)?,
            })
        })?;
        let sessions = sessions.into_iter().map(|(_, session)| session).collect();
        transcripts::take_over(self.app, name, About { sessions, ..about }, failures)
    }

    fn share(&self, from: &Path, to: &Path) -> io::Result<()> {
        share(from, to, || self.lacks() == 0)
    }
}

fn about(row: &Row) -> rusqlite::Result<(String, About)> {
    let about = About {
        title: row.get(1)?,
        cwd: row.get::<_, Option<_>>(2)?.unwrap_or_default(),
        provider: row.get::<_, Option<_>>(3)?.unwrap_or_default(),
        model: row.get(4)?,
        created_at: row.get::<_, Option<_>>(5)?.unwrap_or_default(),
        updated_at: row.get::<_, Option<_>>(6)?.unwrap_or_default(),
        deleted_at: row.get(7)?,
        packed_at: row.get(8)?,
        images_erased: row.get::<_, Option<i64>>(9)?.is_some(),
        ..About::default()
    };
    Ok((row.get(0)?, about))
}

fn all<T>(
    db: &Connection,
    sql: &str,
    params: impl Params,
    read: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(db.prepare_cached(sql)?.query_map(params, read)?.collect::<Result<_, _>>()?)
}

/// Gives a file a second name. A disk that knows no such thing gets a copy, and one that is gone there is left out.
fn share(from: &Path, to: &Path, has_spare: impl FnOnce() -> bool) -> io::Result<()> {
    fs::create_dir_all(to.parent().unwrap_or(to))?;
    let copy = || if has_spare() { copy(from, to) } else { Err(ErrorKind::StorageFull.into()) };
    match fs::hard_link(from, to).or_else(|_| if to.exists() { Ok(()) } else { copy() }) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// Under its name a file is whole, wherever a copy was cut.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    fs::copy(from, &part)?;
    fs::rename(part, to)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_was_cut_is_not_taken_for_a_file() {
        let folder = std::env::temp_dir().join(format!("boite-cut-{}", std::process::id()));
        let to = folder.join("one.jsonl.zst");
        // It opens, has no second name on another disk, and cannot be read from its start.
        let cut = Path::new("/proc/self/mem");
        for _ in 0..2 {
            assert!(share(cut, &to, || true).is_err() && !to.exists(), "half a file is none");
        }
        let full = share(cut, &to, || false).unwrap_err();
        assert!(crate::import::disk::is_full(&full), "nobody waits for it, so it leaves the disk some room: {full}");
        fs::write(folder.join("whole"), "all of it").unwrap();
        copy(&folder.join("whole"), &to).unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), "all of it", "over what was left of the last try");
        fs::remove_dir_all(folder).unwrap();
    }
}
