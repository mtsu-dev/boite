//! What only a Mac has.

mod behind;
mod changes;
pub mod computer;
pub mod desktop;
mod events;
mod fence;
pub mod machine;
mod processes;
mod sandbox;
mod tools;
pub mod view;

pub use behind::Behind;
pub use changes::{Changes, Tree};
pub use fence::fence;
pub use processes::*;
pub use sandbox::Walls;
pub use tools::{git, has_tools, hush_tools, hushed};

use super::unix::family::Process;
use rustix::process::Pid;
use std::{
    fs,
    future::pending,
    io,
    path::{Path, PathBuf},
};

/// What counts the bytes of the disks and of the network for an agent, in the words of the contract.
pub const METERS: [&str; 2] = ["macos-rusage", "unavailable"];

/// What holds the machine back from its sleep, the first that is allowed to.
pub const AWAKE: &[&[&str]] = &[&["caffeinate", "-i"]];

/// Whether what happens on the disk of a folder all goes through this system, which tells of nothing else.
pub fn is_heard(folder: &Path) -> bool {
    rustix::fs::statfs(folder).is_ok_and(|disk| disk.f_flags & libc::MNT_LOCAL as u32 != 0)
}

/// Nothing here ends a process with the one that started it.
pub fn apart() -> Option<std::process::Command> {
    None
}

/// Nor says more than that this process is to end.
pub fn is_stopped() -> bool {
    false
}

/// Nothing here keeps conversations apart.
pub fn launcher() -> Option<&'static str> {
    None
}

pub fn handed(_leader: Pid, _born: u64, _all: &[Process]) -> Option<Process> {
    None
}

/// Every program finds them by itself.
pub fn certificates() -> Option<String> {
    None
}

/// The folder of a person's documents, where the system says that it is elsewhere than in `~/Documents`: it never does.
pub fn documents() -> Option<PathBuf> {
    None
}

/// Only Linux is told that a file is not read again.
pub fn read_once(_: &fs::File) {}

/// The system does that well by itself.
pub fn share_memory() {}

/// And this.
pub fn give_back_memory() {}

/// What a machine that names no language is taken for. This system has no `C.UTF-8` before its version 26.
pub const LANGUAGE: &str = "en_US.UTF-8";

/// Xcode plays iPhones here.
pub const SIMULATORS: bool = true;

/// Where Android Studio puts its tools, from the home folder.
pub const ANDROID_SDK: &str = "Library/Android/sdk";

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

/// Whether an adapter is on the network that this machine is on, by its name alone. `is_made` knows the others.
pub fn adapters(is_made: fn(&str) -> bool) -> Box<dyn Fn(&str) -> bool> {
    Box::new(move |name| !is_made(name))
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
