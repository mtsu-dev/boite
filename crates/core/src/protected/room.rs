//! A closed room around a copy of a project, and what is done with what ran in it.

use super::{Bound, copy::Copy, said};
use crate::error::{Result, refuse};
use api::RequestId;
use host::sandbox::{self, Sandbox};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Of each output, how much an agent is told.
const MOST: usize = 1 << 20;

pub struct Room {
    /// What it was made for.
    pub edition: String,
    sandbox: Arc<Sandbox>,
    pub copy: Copy,
}

/// How a command ended, in the words of the tool.
#[derive(Debug, Serialize)]
pub struct Ended {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    /// It said more than that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
}

impl Room {
    /// Copies the project and closes the walls around the copy, in a new folder under `place`.
    pub async fn open(bound: &Bound, edition: String, secrets: Vec<PathBuf>, place: &Path) -> Result<Self> {
        let (from, scratch) = (bound.checkout.clone(), place.join(RequestId::new().to_string()));
        let (reads, hidden) = (bound.reads.clone(), secrets.clone());
        let copy = host::task::spawn_blocking(move || Copy::make(&from, &scratch, hidden, reads)).await??;
        let room = sandbox::Room {
            scratch: copy.scratch.clone(),
            folder: copy.root.clone(),
            shown_at: copy.from.clone(),
            fixed: copy.fixed(),
            secrets,
        };
        match Sandbox::open(room).await {
            Ok(sandbox) => Ok(Self { edition, sandbox: sandbox.into(), copy }),
            Err(why) => {
                super::copy::wipe(&copy.scratch);
                Err(said(why))
            }
        }
    }

    /// Runs a command in it. All that it started has ended by then.
    pub async fn run(&self, program: &str, args: &[String], cwd: Option<&str>, limit: Duration) -> Result<Ended> {
        let cwd = self.copy.from.join(cwd.unwrap_or_default());
        let command = self.sandbox.command(program, args, &cwd).map_err(said)?;
        let done = host::capture(command, &[], limit, MOST, || {}).await.map_err(said)?;
        let Some(status) = done.status else { refuse!("execution.scope: the time of what was granted is over") };
        let text = |said: Vec<u8>| String::from_utf8_lossy(&said).into_owned();
        let truncated = done.is_cut.then_some(true);
        Ok(Ended { code: status.code().unwrap_or(-1), stdout: text(done.stdout), stderr: text(done.stderr), truncated })
    }
}

impl Drop for Room {
    /// Nothing of it stays. To erase a project takes a while, and nobody waits for that.
    fn drop(&mut self) {
        let (sandbox, scratch) = (self.sandbox.clone(), self.copy.scratch.clone());
        std::thread::spawn(move || {
            if let Err(error) = sandbox.close() {
                crate::error::log!("a closed room left something of its walls: {error:#}");
            }
            super::copy::wipe(&scratch);
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{env, fs};

    /// A room around a project with these files, unless this machine closes none. It says so then: nothing was tried.
    async fn room(files: &[(&str, &str)]) -> Option<(PathBuf, Room)> {
        let base = env::temp_dir().join(format!("boite-protected-{}", RequestId::new()));
        fs::create_dir_all(base.join("project")).unwrap();
        let base = super::super::copy::plain(&base).unwrap();
        for (path, text) in files {
            let file = base.join("project").join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let bound = Bound { checkout: base.join("project"), branch: None, reads: vec![] };
        let place = host::place(&base).unwrap();
        match Room::open(&bound, "one".into(), vec![], &place).await {
            Ok(room) => Some((base, room)),
            Err(why) => {
                eprintln!("NOT RUN: this machine closes no room: {}", why.problem().message);
                None
            }
        }
    }

    async fn sh(room: &mut Room, script: &str) -> (Ended, Result<Vec<String>>) {
        let limit = Duration::from_secs(20);
        let ended = room.run("/bin/sh", &["-c".into(), script.into()], None, limit).await.unwrap();
        (ended, room.copy.publish())
    }

    #[tokio::test]
    async fn what_was_made_in_it_reaches_the_project_and_nothing_else_does() {
        let files = [("src/a.txt", "one"), ("old.txt", "old"), (".env", "KEY=hidden"), (".git/HEAD", "ref")];
        let Some((base, mut room)) = room(&files).await else { return };
        let project = base.join("project");
        let script = "ls -A; echo two > src/a.txt; mkdir new; echo made > new/b.txt; rm old.txt; echo no >&2; exit 3";
        let (ended, published) = sh(&mut room, script).await;
        assert_eq!((ended.code, &*ended.stdout, &*ended.stderr), (3, "old.txt\nsrc\n", "no\n"));
        assert_eq!(published.unwrap(), ["new/b.txt", "src/a.txt", "old.txt"]);
        let read = |path: &str| fs::read_to_string(project.join(path)).unwrap();
        assert_eq!(
            (read("src/a.txt"), read("new/b.txt"), read(".env")),
            ("two\n".into(), "made\n".into(), "KEY=hidden".into())
        );
        assert!(!project.join("old.txt").exists());

        // A second command goes on from there, and one that ends with a secret or a link changes nothing.
        let (_, published) = sh(&mut room, "echo three > src/a.txt; echo KEY=1 > .env.local").await;
        assert!(published.unwrap_err().problem().message.contains("not publishable"));
        assert_eq!(read("src/a.txt"), "two\n");
        let (_, published) = sh(&mut room, "rm .env.local; ln -s /etc/passwd link").await;
        assert!(published.unwrap_err().problem().message.contains("not publishable"));

        // Nor does it write over what somebody changed meanwhile.
        fs::write(project.join("new/b.txt"), "by the person").unwrap();
        let (_, published) = sh(&mut room, "rm link; echo mine > new/b.txt").await;
        assert!(published.unwrap_err().problem().message.contains("host file changed since capture"));
        assert_eq!(read("new/b.txt"), "by the person");
        drop(room);
        // Its folder goes at the same time, on a thread of its own.
        crate::protected::copy::wipe(&base);
    }
}
