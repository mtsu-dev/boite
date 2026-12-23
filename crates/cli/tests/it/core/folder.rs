//! The folder of a test, and the project in it.

use super::PATIENCE;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

/// A folder that goes with the test.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let folder =
            std::env::temp_dir().join(format!("boite-it-{}-{}", std::process::id(), MADE.fetch_add(1, Relaxed)));
        fs::create_dir_all(folder.join("project")).unwrap();
        Self(folder)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Where the core keeps everything.
    pub fn data(&self) -> PathBuf {
        self.0.join("data")
    }

    /// The journal, for what no client can do to it.
    pub fn journal(&self) -> rusqlite::Connection {
        let journal = rusqlite::Connection::open(self.data().join("boite.db")).unwrap();
        journal.busy_timeout(PATIENCE).unwrap();
        journal
    }

    /// The process that has the only conversation, as the journal knows it.
    pub fn agent(&self) -> Value {
        let run = self.journal().query_row("SELECT data FROM runs", (), |row| row.get::<_, String>(0)).unwrap();
        serde_json::from_str::<Value>(&run).unwrap()["child"].clone()
    }

    /// The files outside the core's own folder that hold some words.
    pub fn holding(&self, words: &str) -> Vec<PathBuf> {
        fn look(folder: &Path, words: &str) -> Vec<PathBuf> {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            let held = entries.flat_map(|entry| match entry.file_type() {
                Ok(kind) if kind.is_dir() => look(&entry.path(), words),
                Ok(kind) if kind.is_file() && has(&entry.path(), words) => vec![entry.path()],
                _ => vec![],
            });
            held.collect()
        }
        fn has(file: &Path, words: &str) -> bool {
            fs::read(file).is_ok_and(|bytes| bytes.windows(words.len()).any(|part| part == words.as_bytes()))
        }
        look(self.path(), words).into_iter().filter(|file| !file.starts_with(self.data())).collect()
    }

    /// Has every conversation be one its agent never heard of, by the name of `session`.
    pub fn lose(&self, session: &str) {
        self.journal().execute("UPDATE threads SET data = json_set(data, '$.sessionId', ?1)", [session]).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Git as a person who set nothing up has it.
pub fn git(folder: &Path, args: &[&str]) -> String {
    let identity = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "-c", "init.defaultBranch=main"];
    let output = Command::new("git").current_dir(folder).args(identity).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().into()
}

pub fn write(folder: &Path, name: &str, text: impl AsRef<[u8]>) {
    fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
    fs::write(folder.join(name), text).unwrap();
}

/// The project of a test, with a first commit.
pub fn repository(folder: &Folder) -> PathBuf {
    let project = folder.path().canonicalize().unwrap().join("project");
    write(&project, "src/main.rs", "one\ntwo\n");
    write(&project, "old name.txt", "a file that will have another name\n".repeat(5));
    git(&project, &["init", "-q"]);
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "first"]);
    project
}
