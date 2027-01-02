//! The versions of the journal: how one becomes the next, and how an older program gets its own back.

use super::Db;
use crate::error::Result;
use anyhow::{Context, ensure};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// What makes a journal, in order: the first step from nothing, each other from the version before it. Once a person
/// lives on this core, none of them changes any more: a new shape is one more file at the end, an `include_str!` each,
/// as `scripts/ci/core-kind.ts` counts them.
pub(super) const STEPS: &[&str] = &[
    // One a line, which they also count on.
    include_str!("schema.sql"),
    include_str!("indexes.sql"),
    include_str!("running.sql"),
    include_str!("words.sql"),
    include_str!("waiting.sql"),
    include_str!("calling.sql"),
    include_str!("walked.sql"),
    include_str!("counted.sql"),
];
/// The version of the journal this program reads and writes.
pub const VERSION: usize = STEPS.len();

/// Brings a journal to the version of `steps`, each in one change with its number. One that somebody lives on first has
/// its log moved into the file: what [`take_back`] goes back to.
pub(super) fn migrate(Db(db, _): &Db, steps: &[&str]) -> anyhow::Result<()> {
    let version = version(db)?;
    ensure!(
        version <= steps.len(),
        "a newer Boite wrote it (version {version}, this one reads up to {}); update Boite to open it",
        steps.len()
    );
    if version > 0 && version < steps.len() {
        let is_busy: bool = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        ensure!(!is_busy, "another program has the journal open");
    }
    for (step, version) in steps.iter().zip(1..).skip(version) {
        db.execute_batch(&format!("BEGIN; {step}; PRAGMA user_version = {version}; COMMIT;"))
            .with_context(|| format!("the journal could not be brought to version {version}"))?;
    }
    Ok(())
}

fn version(db: &Connection) -> rusqlite::Result<usize> {
    db.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0)).map(|version| version as usize)
}

/// Undoes what a newer program that did not [stay](super::Store::keep) made of the journal at `path`, unless this one
/// can read it. No core may run.
pub fn take_back(path: &Path) -> Result<()> {
    undo(path, STEPS)
}

fn undo(path: &Path, steps: &[&str]) -> Result<()> {
    if version(&Db::open(path, "")?.0)? <= steps.len() {
        return Ok(());
    }
    for log in ["-wal", "-shm"] {
        let log = PathBuf::from(format!("{}{log}", path.display()));
        if log.exists() {
            fs::remove_file(log)?;
        }
    }
    Ok(migrate(&Db::open(path, "")?, steps)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `store` says of itself: its version, and the words in it.
    fn told(db: &Db) -> (usize, Vec<String>) {
        (version(&db.0).unwrap(), db.all("SELECT * FROM said", [], |row| row.get(0)).unwrap())
    }

    #[test]
    fn a_journal_goes_through_the_steps_it_lacks_and_back() {
        let folder = std::env::temp_dir().join(format!("boite-steps-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("journal");
        let open = || Db::open(&path, "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;").unwrap();
        let say = |db: &Db, word: &str| db.0.execute("INSERT INTO said VALUES (?1)", [word]).unwrap();
        let first = "CREATE TABLE said (word TEXT)";
        let second = "UPDATE said SET word = word || '!'";

        let db = open();
        migrate(&db, &[first]).unwrap();
        say(&db, "one");
        drop(db);
        // A step that fails leaves nothing of itself, and those before it stay.
        let db = open();
        let wrong = "INSERT INTO said VALUES ('half'); INSERT INTO nowhere VALUES (1)";
        assert!(format!("{:#}", migrate(&db, &[first, second, wrong]).unwrap_err()).contains("version 3"));
        drop(db);
        assert_eq!(told(&open()), (2, vec!["one!".into()]));
        assert!(migrate(&open(), &[first]).unwrap_err().to_string().contains("version 2, this one reads up to 1"));

        // Here is the program from before the second step.
        say(&open(), "two");
        undo(&path, &[first]).unwrap();
        assert_eq!(told(&open()), (1, vec!["one".into()]));
        // What a newer program said in the same shape is not lost.
        say(&open(), "three");
        undo(&path, &[first]).unwrap();
        assert_eq!(told(&open()), (1, vec!["one".into(), "three".into()]));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_journal_of_each_earlier_version_becomes_one_of_today_and_goes_back() {
        let folder = std::env::temp_dir().join(format!("boite-versions-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for earlier in (1..VERSION).map(|version| &STEPS[..version]) {
            let path = folder.join(earlier.len().to_string());
            let db = Db::open(&path, "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;").unwrap();
            migrate(&db, earlier).unwrap();
            db.0.execute("INSERT INTO threads (id, data) VALUES ('one', '{\"projectId\":\"here\"}')", []).unwrap();
            let shape = |db: &Db| db.one::<String>("SELECT group_concat(sql) FROM sqlite_schema", []).unwrap();
            let before = shape(&db);
            migrate(&db, STEPS).unwrap();
            assert_ne!(shape(&db), before);
            drop(db);
            undo(&path, earlier).unwrap();
            assert_eq!(shape(&Db::open(&path, "").unwrap()), before);
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
