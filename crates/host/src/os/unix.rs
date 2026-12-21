//! Linux and macOS.

use crate::frame::Exit;
use anyhow::{Context, Result};
use rustix::process::{Pid, Signal, kill_process_group};
use std::{
    fs,
    os::unix::{
        fs::PermissionsExt,
        process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    time::Duration,
};
use tokio::{
    net::{UnixListener, UnixStream},
    process::Command,
};

pub type Stream = UnixStream;

fn socket(dir: &Path) -> PathBuf {
    dir.join("host.sock")
}

pub async fn connect(dir: &Path) -> std::io::Result<Stream> {
    UnixStream::connect(socket(dir)).await
}

/// Where the core finds the host: a socket only this user can open.
pub struct Listener(UnixListener);

impl Listener {
    pub fn bind(dir: &Path) -> Result<Self> {
        let path = socket(dir);
        // The core found nobody behind it, or it would not have started this host.
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).with_context(|| format!("could not listen on {}", path.display()))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Self(listener))
    }

    pub async fn accept(&mut self) -> std::io::Result<Stream> {
        Ok(self.0.accept().await?.0)
    }
}

/// Starts the host so that nothing ends it with the core: its own session, no pipe back.
pub fn detached(program: &Path, dir: &Path) -> std::io::Result<()> {
    let log = fs::File::create(dir.join("host.log"))?;
    let mut command = std::process::Command::new(program);
    command.arg("host").arg(dir).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log).process_group(0);
    command.spawn().map(drop)
}

/// The child leads a group of its own, which [`kill`] ends as a whole.
pub fn own_group(command: &mut Command) {
    command.process_group(0);
}

/// What a dead agent leaves behind becomes a child of the host rather than of the system, so it can be found.
pub fn adopt_orphans() {
    #[cfg(target_os = "linux")]
    let _ = rustix::process::set_child_subreaper(Some(rustix::process::getpid()));
}

pub fn kill(pid: u32, grace: Duration) {
    let Some(group) = i32::try_from(pid).ok().and_then(Pid::from_raw) else { return };
    let _ = kill_process_group(group, Signal::TERM);
    tokio::spawn(async move {
        tokio::time::sleep(grace).await;
        let _ = kill_process_group(group, Signal::KILL);
    });
}

/// The files a program of that name can be.
pub fn names(program: &str) -> impl Iterator<Item = String> + use<> {
    std::iter::once(program.to_string())
}

pub fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

pub fn exit(status: ExitStatus) -> Exit {
    Exit { code: status.code(), signal: status.signal() }
}
