//! A closed room for the commands of somebody who is not at this machine.
//!
//! What runs in it sees the programs of the system, one folder that it may change, and nothing else of this computer:
//! no other file, no network, no process, no variable. Each system has walls of its own. Where there are none, or where
//! they do not hold, the room says why and nothing ever runs without it.

use crate::os::Walls;
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// What a room is made around. Its paths are plain: no link leads to them.
#[derive(Clone, Debug)]
pub struct Room {
    /// A folder nobody else uses, for what the walls need themselves.
    pub scratch: PathBuf,
    /// The folder what runs in it works in, and where that one believes to be.
    pub folder: PathBuf,
    pub shown_at: PathBuf,
    /// Files of it that may be read and never changed, by their paths in it.
    pub fixed: Vec<String>,
    /// What must never be seen in it, wherever it is.
    pub secrets: Vec<PathBuf>,
}

pub struct Sandbox {
    room: Room,
    walls: Walls,
}

impl Sandbox {
    /// Whether this machine has what it takes to make one. Only [`open`](Self::open) knows whether it works.
    pub fn is_there() -> bool {
        Walls::are_there()
    }

    /// Makes a room, and has a program try its walls.
    pub async fn open(room: Room) -> Result<Self> {
        Ok(Self { walls: Walls::raise(&room).await?, room })
    }

    /// A command that will run in it, from a folder that is named as the room shows it.
    pub fn command(&self, program: &str, args: &[String], cwd: &Path) -> Result<Command> {
        let Room { folder, shown_at, .. } = &self.room;
        let real = cwd.strip_prefix(shown_at).ok().map(|inside| folder.join(inside));
        let is_plain = |real: &PathBuf| real.canonicalize().is_ok_and(|found| found == *real) && real.is_dir();
        match real.filter(is_plain) {
            Some(real) => self.walls.command(&self.room, program, args, cwd, &real),
            None => bail!("execution.cwd: expected a real directory in the captured checkout"),
        }
    }

    /// Takes away what the system kept of it. What ran in it has ended by now.
    pub fn close(&self) -> Result<()> {
        self.walls.fall()
    }
}

/// Whether one of two paths holds the other.
pub(crate) fn overlap(one: &Path, other: &Path) -> bool {
    one.starts_with(other) || other.starts_with(one)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::{Captured, capture};
    use std::fs;
    #[cfg(unix)]
    use std::time::Duration;

    /// A room around a folder with one file, unless this machine cannot make one. It says so then: nothing was tried.
    async fn room(name: &str, change: impl FnOnce(&mut Room)) -> Option<Sandbox> {
        let scratch = std::env::temp_dir().join(format!("boite-room-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        fs::create_dir_all(scratch.join("project")).unwrap();
        let scratch = scratch.canonicalize().unwrap();
        let folder = scratch.join("project");
        fs::write(folder.join("kept.txt"), "kept").unwrap();
        fs::write(scratch.join("outside.txt"), "secret").unwrap();
        let mut room = Room { scratch, folder, shown_at: "/work/project".into(), fixed: vec![], secrets: vec![] };
        change(&mut room);
        match Sandbox::open(room).await {
            Ok(sandbox) => Some(sandbox),
            Err(why) => {
                eprintln!("NOT RUN: this machine closes no room: {why:#}");
                None
            }
        }
    }

    #[cfg(unix)]
    async fn sh(sandbox: &Sandbox, script: &str) -> (Option<i32>, String) {
        let args = ["-c".to_string(), script.to_string()];
        let command = sandbox.command("/bin/sh", &args, Path::new("/work/project")).unwrap();
        let limit = Duration::from_secs(20);
        let Captured { status, stdout, stderr, .. } = capture(command, &[], limit, 1 << 20, || {}).await.unwrap();
        let said = [stdout, stderr].map(|said| String::from_utf8_lossy(&said).into_owned()).concat();
        (status.and_then(|status| status.code()), said)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn what_runs_in_a_room_sees_its_folder_and_nothing_else() {
        let Some(sandbox) = room("sight", |_| {}).await else { return };
        let outside = sandbox.room.scratch.join("outside.txt");
        let script = format!(
            "cat kept.txt; pwd; ls -A /home/tool | wc -l; test -e {} && echo seen; test -e /etc/passwd && echo users; \
             ls /proc | grep -c '^[0-9]' ; env | grep -c CARGO; echo made > made.txt",
            outside.display()
        );
        let (code, said) = sh(&sandbox, &script).await;
        let lines: Vec<_> = said.lines().map(str::trim).collect();
        assert_eq!((code, lines[0], lines[1]), (Some(0), "kept/work/project", "0"), "{said}");
        assert!(!said.contains("seen") && !said.contains("users"), "{said}");
        assert_eq!(lines.last(), Some(&"0"), "a variable of this process went in: {said}");
        assert_eq!(fs::read_to_string(sandbox.room.folder.join("made.txt")).unwrap(), "made\n");
        fs::remove_dir_all(&sandbox.room.scratch).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn no_network_no_service_and_no_room_of_its_own() {
        let Some(sandbox) = room("walls", |_| {}).await else { return };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let script = format!(
            "(exec 5<>/dev/tcp/127.0.0.1/{port}) 2>/dev/null && echo reached; unshare -Ur true 2>/dev/null && echo room; \
             mount -t tmpfs none /tmp 2>/dev/null && echo mounted; echo done"
        );
        let (_, said) = sh(&sandbox, &format!("exec bash -c '{script}'")).await;
        assert_eq!(said.trim(), "done");
        fs::remove_dir_all(&sandbox.room.scratch).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_fixed_file_is_read_and_never_written_and_what_is_left_ends_with_its_command() {
        let Some(sandbox) = room("fixed", |room| room.fixed.push("kept.txt".into())).await else { return };
        let (_, said) = sh(&sandbox, "cat kept.txt; echo no > kept.txt; (sleep 0.3; echo late > late.txt) & ").await;
        assert!(said.starts_with("kept") && said.contains("Read-only"), "{said}");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!sandbox.room.folder.join("late.txt").exists(), "it went on after its command");
        fs::remove_dir_all(&sandbox.room.scratch).unwrap();
    }

    #[tokio::test]
    async fn a_command_starts_nowhere_but_in_the_folder() {
        let Some(sandbox) = room("cwd", |_| {}).await else { return };
        for cwd in ["/work", "/work/project/none", "/work/project/../.."] {
            assert!(sandbox.command("true", &[], Path::new(cwd)).is_err(), "{cwd}");
        }
        sandbox.close().unwrap();
        fs::remove_dir_all(&sandbox.room.scratch).unwrap();
    }
}
