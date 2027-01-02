//! What differs from one system to another. Each file offers the same functions. A phone runs the kernel of Linux, so
//! `linux` is every Unix but macOS.

// Those of if-watch for Linux weigh a megabyte in the program, to read what nobody here asks.
#[cfg_attr(target_os = "linux", path = "linux/addresses.rs")]
mod addresses;
#[cfg(any(windows, target_os = "macos"))]
mod came;
#[cfg(unix)]
mod grants;
#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(windows, target_os = "macos"))]
pub mod mouse;
#[cfg(any(windows, test))]
mod orphans;
#[cfg(any(windows, test))]
mod quiet;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

pub use addresses::Addresses;

pub mod sherpa;
#[cfg_attr(target_os = "linux", path = "linux/subvolume.rs")]
pub mod subvolume;

use crate::{
    frame::{Exit, Process},
    server::Counts,
};
use std::{
    env,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    pin::Pin,
    process::{self, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    process::{Child, ChildStderr, Command},
};

/// The program that this is. A host outlives the package it came with, and then it is the one of the next at that place,
/// or else its own, which Linux keeps for as long as it runs.
pub fn program() -> io::Result<PathBuf> {
    let own = env::current_exe()?;
    let next = PathBuf::from(own.to_string_lossy().trim_end_matches(" (deleted)"));
    let kept = PathBuf::from(format!("/proc/{}/exe", process::id()));
    Ok([own, next].into_iter().find(|place| place.exists()).unwrap_or(kept))
}

/// What is to become of all that this process started, for whoever has it end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// It ends too: a person closes this one.
    Close,
    /// It ends too: its terminal is gone. The system says so, and the shell may say it again.
    Gone,
    /// It ends too, and is taken up when this one is back: its service is stopped.
    Stop,
    /// It goes on: its service starts again at once.
    Restart,
}

/// Whether to look into a folder, by its path in the one that is watched.
pub type Enters = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// Whether the system tells of each change of a file, there or not: nobody hears what is done behind a link, nor what
/// another machine does to its disk.
pub fn is_told(path: &Path) -> bool {
    let is_link = |path: &Path| path.symlink_metadata().is_ok_and(|it| it.is_symlink());
    !path.ancestors().any(is_link) && path.ancestors().find(|path| path.exists()).is_some_and(is_heard)
}

/// What is at a path, or behind an open file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub kind: Kind,
    /// Under how many names it is there.
    pub links: u64,
    /// The disk it is on, and its number there.
    pub id: [u64; 2],
    pub size: u64,
    /// When its bytes were written, and when anything of it changed: nanoseconds since 1970.
    pub written: i128,
    pub changed: i128,
    /// Who may do what with it, where the system says so.
    pub mode: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// A link, a pipe, a device.
    Other,
}

impl Look {
    pub fn is_file(&self) -> bool {
        self.kind == Kind::File
    }

    pub fn is_folder(&self) -> bool {
        self.kind == Kind::Folder
    }
}

/// A child that has just started, with pipes or in a terminal.
pub struct Started {
    pub pid: u32,
    pub group: Group,
    pub input: Box<dyn AsyncWrite + Send + Unpin>,
    pub output: Box<dyn AsyncRead + Send + Unpin>,
    /// A terminal shows its errors with the rest.
    pub errors: Option<ChildStderr>,
    pub screen: Option<Screen>,
    /// How it ends, once it has.
    pub exit: Pin<Box<dyn Future<Output = Exit> + Send>>,
}

/// A browser that has just started. What drives it goes through a pipe of its own, which no other process can open,
/// and it ends by itself when that pipe does. On Windows it ends with this.
pub struct Driven {
    pub child: Child,
    /// To it, and from it.
    pub pipe: Option<(Box<dyn AsyncWrite + Send + Unpin>, Box<dyn AsyncRead + Send + Unpin>)>,
    /// It was asked to close, and may still write its profile down once nobody drives it.
    pub is_closing: bool,
    group: Group,
}

impl Driven {
    /// Ends what is left of it, with all that it started.
    pub fn end(&self) {
        self.group.end();
    }
}

/// An agent that reaches nothing of this machine but its project, its account and what they need, whatever it runs.
#[derive(Clone, Debug)]
pub struct Fence {
    pub program: String,
    pub args: Vec<String>,
    /// The folder it works in, and the project whose files these are.
    pub cwd: PathBuf,
    pub project: Option<PathBuf>,
    /// Boite made that folder for it, in its data.
    pub is_ours: bool,
    /// Its account, and a folder for what it needs only now.
    pub home: PathBuf,
    pub scratch: PathBuf,
    /// Of Boite: its data, which has the logins of the other agents, and its own program.
    pub data: PathBuf,
    pub boite: PathBuf,
    /// What starts it in the box of its conversation, on a system that has one for each: the fence then goes up inside.
    pub launcher: Option<String>,
}

/// The same, to start behind its fence.
#[derive(Clone, Debug)]
pub struct Fenced {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, Option<String>)>,
}

/// What the processes of a group use together.
#[derive(Clone, Copy, Debug, Default)]
pub struct Usage {
    pub processes: u32,
    /// The time they have kept a processor for so far.
    pub busy: Duration,
    pub memory: u64,
    pub resident: Option<u64>,
}

/// What a group read and wrote on the disks and over the network, or `None` where the system does not say.
#[derive(Clone, Debug, Default)]
pub struct Moved {
    pub disk: Option<Counts>,
    pub network: Option<Counts>,
}

impl Group {
    /// Ends all of it: asks first, and gives those who hear that `grace`. `is_leaving`: it may be ending by itself.
    pub fn finish(&self, grace: Duration, is_leaving: bool) {
        let late = Instant::now() + grace;
        if self.ask() || is_leaving {
            while self.is_there() && Instant::now() < late {
                sleep(Duration::from_millis(20));
            }
        }
        self.end();
    }

    /// Ends one of its processes and what that one started. Another that has its number by now stays.
    pub fn end_one(&self, pid: u32, since: u64) {
        let all = self.running();
        let is_it = |process: &Process| process.pid == pid && process.since == since;
        let mut doomed: Vec<_> = all.iter().filter(|process| is_it(process)).map(|process| process.pid).collect();
        let mut seen = 0;
        while let Some(parent) = doomed.get(seen).copied() {
            let children =
                all.iter().filter(|process| process.parent == Some(parent) && !doomed.contains(&process.pid));
            doomed.extend(children.map(|process| process.pid).collect::<Vec<_>>());
            seen += 1;
        }
        doomed.into_iter().for_each(end_process);
    }
}

/// Starts a child that speaks through pipes, as the agent of somebody or as anything else.
pub fn spawn(mut command: Command, agent: Option<(&Keeper, &str)>) -> io::Result<Started> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let (mut child, group) = Group::spawn(&mut command, agent)?;
    Ok(Started {
        pid: child.id().unwrap_or_default(),
        group,
        input: Box::new(child.stdin.take().expect("piped")),
        output: Box::new(child.stdout.take().expect("piped")),
        errors: child.stderr.take(),
        screen: None,
        exit: Box::pin(async move { child.wait().await.map(exit).unwrap_or_default() }),
    })
}

/// A short name for a data folder, the same whoever asks and however the path is written.
fn short_name(dir: &Path) -> io::Result<String> {
    let mut hash = DefaultHasher::new();
    real(dir)?.hash(&mut hash);
    Ok(format!("{:016x}", hash.finish()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn nobody_hears_what_is_done_behind_a_link() {
        let folder = env::temp_dir().join(format!("boite-told-{}", process::id()));
        fs::create_dir_all(folder.join("real")).unwrap();
        let folder = real(&folder).unwrap();
        fs::write(folder.join("real/file"), "").unwrap();
        symlink("real/file", folder.join("file")).unwrap();
        symlink("real", folder.join("linked")).unwrap();
        let told = ["real/file", "real/none/none", "file", "linked/file"].map(|name| is_told(&folder.join(name)));
        assert_eq!(told, [true, true, false, false]);
        fs::remove_dir_all(folder).unwrap();
    }
}
