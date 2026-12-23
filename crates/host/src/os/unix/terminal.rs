//! The terminal of a child, and the shell of a person.

use super::{Group, exit, is_program};
use crate::{
    frame::Size,
    os::{
        Started,
        unix::family::{Family, lead},
    },
};
use rustix::{
    fs::{Mode, OFlags},
    io::{FdFlags, fcntl_setfd, ioctl_fionbio},
    process::{Signal, ioctl_tiocsctty},
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
    termios::{Winsize, tcsetwinsize},
};
use std::{
    env,
    ffi::OsStr,
    io,
    os::{
        fd::{BorrowedFd, OwnedFd},
        unix::process::CommandExt,
    },
    path::PathBuf,
};
use tokio::{net::unix::pipe, process::Command};

/// Starts a child in a terminal of its own.
pub fn open(mut command: Command, size: Size) -> io::Result<Started> {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    fcntl_setfd(&master, FdFlags::CLOEXEC)?;
    ioctl_fionbio(&master, true)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let name = ptsname(&master, vec![])?;
    // It becomes the terminal of the child, never of this process.
    let slave = rustix::fs::open(&*name, OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC, Mode::empty())?;
    // A Mac gives a terminal no size before somebody opened it.
    let screen = Screen(master.try_clone()?);
    screen.resize(size)?;
    command.stdin(slave.try_clone()?).stdout(slave.try_clone()?).stderr(slave);
    // SAFETY: between fork and exec a child may only make system calls, and this is one. Its input is open.
    unsafe { lead(command.as_std_mut()).pre_exec(|| Ok(ioctl_tiocsctty(BorrowedFd::borrow_raw(0))?)) };
    let (mut child, family) = Family::spawn(&mut command)?;
    Ok(Started {
        pid: child.id().unwrap_or_default(),
        // A shell at its prompt does not mind being told to end. It does when its terminal goes.
        group: Group { family, polite: Signal::HUP },
        input: Box::new(pipe::Sender::from_owned_fd_unchecked(master.try_clone()?)?),
        output: Box::new(pipe::Receiver::from_owned_fd_unchecked(master)?),
        errors: None,
        screen: Some(screen),
        exit: Box::pin(async move { child.wait().await.map(exit).unwrap_or_default() }),
    })
}

/// The terminal of a child, for as long as this is kept.
pub struct Screen(OwnedFd);

impl Screen {
    pub fn resize(&self, Size { cols, rows }: Size) -> io::Result<()> {
        Ok(tcsetwinsize(&self.0, Winsize { ws_col: cols, ws_row: rows, ws_xpixel: 0, ws_ypixel: 0 })?)
    }
}

/// The shell of this user, and what it is started with. On macOS it is a login shell, as in every terminal there:
/// only such a one reads the files where the package managers put their `PATH`.
pub fn shell() -> (PathBuf, Vec<String>) {
    let named = env::var_os("SHELL").map(PathBuf::from).filter(|shell| is_program(shell));
    let bash = || Some(PathBuf::from("/bin/bash")).filter(|shell| is_program(shell));
    let args = if cfg!(target_os = "macos") { vec!["-l".into()] } else { vec![] };
    (named.or_else(bash).unwrap_or_else(|| "/bin/sh".into()), args)
}

/// Every shell starts in a sandbox here.
pub fn sandbox_path(_path: &OsStr) -> Option<String> {
    None
}

/// The program to start for Git.
pub fn git() -> PathBuf {
    "git".into()
}

/// ConPTY has a build number, which a terminal emulator needs to know. No other system has one.
pub fn conpty() -> Option<u32> {
    None
}
