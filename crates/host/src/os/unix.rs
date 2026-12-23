//! Linux and macOS.

#[cfg(target_os = "linux")]
use super::linux as system;
#[cfg(not(target_os = "linux"))]
use super::macos as system;

pub(super) mod family;
mod files;

pub use family::Table;
pub use files::*;
pub use system::{desktop, view};

use super::{Driven, Moved, Process, Started, Usage, short_name};
use crate::{
    command::locate,
    frame::{Bounds, Exit, News, Size},
};
use anyhow::{Context, Result};
use family::{Family, lead};
use rustix::{
    fs::{Mode, OFlags},
    io::{FdFlags, dup2, fcntl_dupfd_cloexec, fcntl_setfd, ioctl_fionbio},
    process::{Pid, Signal, getuid, ioctl_tiocsctty, kill_process},
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
    termios::{Winsize, tcsetwinsize},
};
use std::{
    env, fs,
    io::{self, Write as _},
    mem::ManuallyDrop,
    os::{
        fd::{BorrowedFd, FromRawFd, OwnedFd},
        unix::{
            fs::PermissionsExt,
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    time::Duration,
};
pub use system::{Changes, FOLLOWS, METERS, Orphans, Tree, graphics, launcher, machine, share_memory, start_key};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream, unix::pipe},
    process::{Child, Command},
    signal::unix::{SignalKind, signal},
    task::spawn_blocking,
    time::{sleep, timeout},
};

pub type Stream = UnixStream;

pub const NO_BROWSER: &str = "true";

/// A library, with those beside it that it needs: where it looks for them is written in it.
///
/// # Safety
/// The library is one whose start may run in this process.
pub unsafe fn library(path: &Path) -> Result<libloading::Library, libloading::Error> {
    // SAFETY: the caller's promise.
    unsafe { libloading::Library::new(path) }
}

/// Goes on as another program, in this very process. Comes back only with why it cannot.
pub fn turn_into(command: &mut std::process::Command) -> io::Error {
    command.exec()
}

/// The path of a socket holds about a hundred bytes. When the data folder leaves no room, the socket is in a folder
/// of this user's own among the temporary files: only its owner can set the permissions of a folder.
fn socket(dir: &Path) -> io::Result<PathBuf> {
    let near = dir.join("host.sock");
    if near.as_os_str().len() <= 100 {
        return Ok(near);
    }
    let folder = PathBuf::from(format!("/tmp/boite-{}", getuid().as_raw()));
    private_folder(&folder)?;
    Ok(folder.join(short_name(dir)? + ".sock"))
}

/// Where the chat apps of this machine may listen for what a person is doing. Those that come in a sandbox have a
/// folder of their own.
pub fn chat_apps() -> Vec<PathBuf> {
    const FOLDERS: [&str; 11] = [
        "",
        "app/com.discordapp.Discord",
        "app/com.discordapp.DiscordCanary",
        "app/com.discordapp.DiscordPTB",
        "app/dev.vencord.Vesktop",
        "app/io.github.equicord.equibop",
        "app/app.legcord.Legcord",
        "app/io.github.spacingbat3.webcord",
        "snap.discord",
        "snap.discord-canary",
        ".flatpak/dev.vencord.Vesktop/xdg-run",
    ];
    let named = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"].into_iter().filter_map(env::var_os);
    // They take the first there is, too.
    let base = named.map(PathBuf::from).find(|base| base.is_absolute()).unwrap_or_else(|| "/tmp".into());
    let folders = FOLDERS.iter().map(|folder| base.join(folder));
    let paths = folders.flat_map(|folder| (0..10).map(move |number| folder.join(format!("discord-ipc-{number}"))));
    paths.filter(|path| path.exists()).collect()
}

/// Where the program listens in which a Boite of before this one keeps its agents.
pub fn keepers() -> PathBuf {
    let named = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|folder| folder.is_absolute());
    named.map_or_else(|| env::temp_dir().join(format!("boite-{}", getuid().as_raw())), |folder| folder.join("boite"))
}

/// Speaks to a program that listens at a path of its own.
pub async fn dial(path: &Path) -> io::Result<Stream> {
    let wrong = |error: io::Error| match error.kind() {
        io::ErrorKind::InvalidInput => {
            io::Error::new(error.kind(), format!("no socket has a path as long as {}", path.display()))
        }
        _ => error,
    };
    UnixStream::connect(path).await.map_err(wrong)
}

/// Only Windows has one that Boite looks at.
pub struct Firewall {
    pub look: Command,
    pub allow: Command,
}

impl Firewall {
    pub const REFUSED: i32 = 77;

    pub fn of(_program: &Path) -> Option<Self> {
        None
    }
}

pub async fn connect(dir: &Path) -> io::Result<Stream> {
    UnixStream::connect(socket(dir)?).await
}

/// Where the core finds the host: a socket only this user can open.
pub struct Listener(UnixListener);

impl Listener {
    pub fn bind(dir: &Path) -> Result<Self> {
        let path = socket(dir)?;
        // The core found nobody behind it, or it would not have started this host.
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).with_context(|| format!("could not listen on {}", path.display()))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Self(listener))
    }

    pub async fn accept(&mut self) -> io::Result<Stream> {
        Ok(self.0.accept().await?.0)
    }
}

/// Starts the host so that nothing ends it with the core: its own session, no pipe back, and out of its service. It takes
/// the time that others need to answer.
pub fn detached(program: &Path, dir: &Path) -> io::Result<()> {
    let mut log = fs::File::create(dir.join("host.log"))?;
    if let Some(mut apart) = system::apart() {
        let said = apart.arg(program).arg("host").arg(dir).stdin(Stdio::null()).output();
        let why = match said {
            Ok(said) if said.status.success() => return Ok(()),
            Ok(said) => String::from_utf8_lossy(&said.stderr).into_owned(),
            Err(error) => error.to_string(),
        };
        // It works all the same, for as long as that service does.
        writeln!(log, "the agents end with the service of this core: {why}")?;
    }
    let mut command = std::process::Command::new(program);
    command.arg("host").arg(dir).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    // A desktop starts its programs without a language, and those of an agent would print `?` for what is not English.
    let named = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
    if !["LANG", "LC_ALL", "LC_CTYPE"].into_iter().any(named) {
        command.env("LANG", system::LANGUAGE);
    }
    lead(&mut command).spawn().map(drop)
}

/// Waits until this process is asked to end. Whether that is the wish of a person, at its terminal or by closing it,
/// and not of a service, which starts it again.
pub async fn told_to_end() -> bool {
    let on = |kind| signal(kind).expect("signals can be heard");
    let (mut service, mut key, mut terminal) =
        (on(SignalKind::terminate()), on(SignalKind::interrupt()), on(SignalKind::hangup()));
    tokio::select! {
        _ = service.recv() => false,
        _ = key.recv() => true,
        _ = terminal.recv() => true,
    }
}

/// These systems hold a program to nothing that another asks for. What takes too much memory is ended by the core.
pub struct Keeper;

impl Keeper {
    pub fn new(_tell: impl Fn(News)) -> io::Result<Self> {
        Ok(Self)
    }

    pub fn hold(&self, _bounds: Bounds) {}
}

/// A child and everything it started, as one thing.
pub struct Group {
    family: Family,
    /// What asks its processes to end.
    polite: Signal,
}

impl Group {
    pub fn spawn(command: &mut Command, _agent: Option<(&Keeper, &str)>) -> io::Result<(Child, Self)> {
        lead(command.as_std_mut());
        let (child, family) = Family::spawn(command)?;
        Ok((child, Self { family, polite: Signal::TERM }))
    }

    pub fn hold(&self, _bounds: Bounds) {}

    /// Only Windows says which process started another that is gone.
    pub fn tidy(&self) {}

    /// Asks it to end, and ends it if it has not after `grace`.
    pub fn kill(&self, grace: Duration) {
        let (family, polite) = (self.family.clone(), self.polite);
        tokio::spawn(async move {
            let asked = family.clone();
            let _ = spawn_blocking(move || asked.signal(polite)).await;
            sleep(grace).await;
            spawn_blocking(move || family.end());
        });
    }

    /// Ends what is left of it, at once.
    pub fn end(&self) {
        self.family.end();
    }

    /// What it uses, or `None` where the system does not say.
    pub fn usage(&self, table: &Table) -> Option<Usage> {
        Some(self.family.usage(table))
    }

    /// Its processes, as far as the system says.
    pub fn inside(&self, table: &Table) -> Vec<Process> {
        self.family.inside(table)
    }

    pub fn running(&self) -> Vec<Process> {
        self.inside(&Table::read())
    }
}

/// What each of these groups moved. One reading of the machine serves them all.
pub fn traffic(groups: &[&Group], table: &Table) -> Vec<Moved> {
    system::traffic(&groups.iter().map(|group| group.family.pids(table)).collect::<Vec<_>>())
}

pub fn end_process(pid: u32) {
    if let Some(pid) = Pid::from_raw(pid.cast_signed()) {
        // One that ended meanwhile needs nothing more.
        let _ = kill_process(pid, Signal::KILL);
    }
}

/// The machine does not go to sleep by itself for as long as this is kept, nor once this process is gone: a program of
/// the system holds it back, and ends with its input.
pub struct Awake(Child);

impl Awake {
    /// Whether this machine has such a program.
    pub fn is_possible() -> bool {
        locate(system::AWAKE[0][0]).is_some()
    }

    pub async fn hold() -> Option<Self> {
        for words in system::AWAKE {
            let mut command = Command::new(locate(words[0])?);
            command.args(&words[1..]).arg("cat").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            let Ok(mut child) = command.kill_on_drop(true).spawn() else { continue };
            // It says so once it holds: `cat` gives back what it is given, and nothing comes from one that was refused.
            let (input, output) = (child.stdin.as_mut().expect("piped"), child.stdout.as_mut().expect("piped"));
            let held = async { input.write_all(b".").await.is_ok() && output.read_u8().await.is_ok() };
            if timeout(Duration::from_secs(5), held).await == Ok(true) {
                return Some(Self(child));
            }
        }
        None
    }

    /// Ends when the machine is not held back any more, though this still is kept.
    pub async fn lost(&mut self) {
        let _ = self.0.wait().await;
    }
}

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

/// What a launcher says of itself, on descriptor 3 of its own.
pub struct Report(io::PipeReader);

impl Report {
    pub fn open(command: &mut Command) -> io::Result<Self> {
        let (report, end) = io::pipe()?;
        ioctl_fionbio(&report, true)?;
        let end = fcntl_dupfd_cloexec(end, 10)?;
        // SAFETY: as for the browser below.
        unsafe {
            command.pre_exec(move || Ok(dup2(&end, &mut ManuallyDrop::new(OwnedFd::from_raw_fd(3)))?));
        }
        Ok(Self(report))
    }

    /// The little there is by now: what the launcher started may keep the other end open.
    pub fn read(mut self) -> String {
        let mut said = [0; 3];
        let read = io::Read::read(&mut self.0, &mut said).unwrap_or(0);
        String::from_utf8_lossy(&said[..read]).into_owned()
    }
}

/// Starts a browser, which reads its orders from descriptor 3 and answers on descriptor 4.
pub fn drive(mut command: Command) -> io::Result<Driven> {
    let ((orders, to), (from, answers)) = (io::pipe()?, io::pipe()?);
    // Above those two, or putting one in its place could close the other.
    let ends = [fcntl_dupfd_cloexec(orders, 10)?, fcntl_dupfd_cloexec(answers, 10)?];
    // SAFETY: between fork and exec a child may only make system calls, and this is one. Descriptors 3 and 4 are the
    // child's own by then, whatever they were here, and what stands for them never closes them.
    unsafe {
        command.pre_exec(move || {
            for (place, end) in (3..).zip(&ends) {
                dup2(end, &mut ManuallyDrop::new(OwnedFd::from_raw_fd(place)))?;
            }
            Ok(())
        });
    }
    let (child, group) = Group::spawn(&mut command, None)?;
    let (to, from) = (pipe::Sender::from_owned_fd(to.into())?, pipe::Receiver::from_owned_fd(from.into())?);
    Ok(Driven { child, pipe: Some((Box::new(to), Box::new(from))), group })
}

/// The browsers this system may have, the one that updates itself first. The rest of the `PATH` comes after.
pub fn browsers() -> Vec<PathBuf> {
    system::BROWSERS.iter().map(PathBuf::from).collect()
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

/// ConPTY has a build number, which a terminal emulator needs to know. No other system has one.
pub fn conpty() -> Option<u32> {
    None
}

/// The files a program of that name can be.
pub fn names(program: &str) -> impl Iterator<Item = String> + use<> {
    std::iter::once(program.to_string())
}

pub fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

/// The system starts a script by itself, with its arguments as they are.
pub fn is_script(_path: &Path) -> bool {
    false
}

pub fn exit(status: ExitStatus) -> Exit {
    Exit { code: status.code(), signal: status.signal() }
}
