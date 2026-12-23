//! What macOS has instead of `/proc`: only the group. A process that leaves it is lost, and nothing is measured.

pub mod desktop;
pub mod view;

use super::{Enters, Process, Usage};
use rustix::process::{Pid, Signal, kill_process_group};
use std::{future::pending, io, os::unix::fs::MetadataExt, path::Path};
use tokio::process::{Child, Command};

/// How the core hears of the processes of an agent, in the words of the contract and in ours.
pub const FOLLOWS: (&str, &str, &str) = ("none", "children", "nothing on macOS says which processes an agent started");

/// What holds the machine back from its sleep, the first that is allowed to.
pub const AWAKE: &[&[&str]] = &[&["caffeinate", "-i"]];

/// The system does that well by itself.
pub fn share_memory() {}

/// The system says when a process started, which is enough to know it again.
pub fn start_key() -> Option<String> {
    None
}

pub const BROWSERS: &[&str] = &[
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
];

/// What has a browser draw on the graphics card. That of a virtual machine loses its device for tens of seconds.
pub fn graphics() -> Option<&'static [&'static str]> {
    let asked = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "kern.hv_vmm_present"]).output();
    asked.is_ok_and(|said| said.stdout.starts_with(b"0")).then_some(&[])
}

/// What changes in a folder: nobody tells yet.
pub struct Changes;

impl Changes {
    pub fn of(_folder: &Path) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn wait(&self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// What changes in a folder and in all that are in it: nobody tells yet.
pub struct Tree;

impl Tree {
    pub fn open(_root: &Path, _enters: Enters, _most: usize) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub async fn next(&mut self) -> io::Result<Vec<String>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// What tells a folder from another that takes its place.
pub fn identity(folder: &Path) -> io::Result<[u64; 2]> {
    std::fs::metadata(folder).map(|found| [found.dev(), found.ino()])
}

pub struct Table;

impl Table {
    pub fn read() -> Self {
        Self
    }
}

#[derive(Clone, Debug)]
pub struct Family(Pid);

impl Family {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        let child = command.spawn()?;
        let leader = child.id().and_then(|pid| Pid::from_raw(pid as i32)).ok_or(io::ErrorKind::NotFound)?;
        Ok((child, Self(leader)))
    }

    pub fn signal(&self, signal: Signal) {
        let _ = kill_process_group(self.0, signal);
    }

    pub fn end(&self) {
        self.signal(Signal::KILL);
    }

    pub fn usage(&self, _table: &Table) -> Option<Usage> {
        None
    }

    pub fn inside(&self, _table: &Table) -> Vec<Process> {
        vec![]
    }
}

/// The system takes them.
pub struct Orphans;

impl Orphans {
    pub fn adopt() -> io::Result<Self> {
        Ok(Self)
    }

    pub async fn ended(&mut self) {
        pending().await
    }

    pub fn bury(&self, _ours: &[u32]) {}
}

pub mod machine {
    use crate::machine::{Disk, Memory, Times};
    use std::{fs, path::PathBuf};

    pub fn label() -> Option<String> {
        Some("macOS".into())
    }

    pub fn release() -> Option<String> {
        let text = fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").unwrap_or_default();
        let after = text.split_once("<key>ProductVersion</key>").map(|(_, after)| after.trim_start());
        let version = after.and_then(|after| after.strip_prefix("<string>")?.split_once('<'));
        Some(version.map_or_else(|| "macOS".into(), |(version, _)| format!("macOS {version}")))
    }

    pub fn policy() -> PathBuf {
        "/Library/Application Support/Boite/policy.json".into()
    }

    pub fn processor() -> Option<String> {
        None
    }

    pub fn times() -> Option<Times> {
        None
    }

    pub fn memory() -> Option<Memory> {
        None
    }

    pub fn limit() -> Option<u64> {
        None
    }

    pub fn disks() -> Vec<Disk> {
        vec![]
    }
}
