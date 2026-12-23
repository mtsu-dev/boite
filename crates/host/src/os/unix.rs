//! Linux and macOS.

#[cfg(target_os = "linux")]
use super::linux as system;
#[cfg(not(target_os = "linux"))]
use super::macos as system;

pub use system::{desktop, view};

use super::{Driven, Process, Started, Usage, short_name};
use crate::{
    command::locate,
    frame::{Exit, Size},
};
use anyhow::{Context, Result};
use rustix::{
    io::{FdFlags, dup2, fcntl_dupfd_cloexec, fcntl_setfd, ioctl_fionbio},
    process::{Pid, Signal, getuid, ioctl_tiocsctty, kill_process, setsid},
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
    termios::{Winsize, tcsetwinsize},
};
use std::{
    env,
    ffi::OsStr,
    fs, io,
    mem::ManuallyDrop,
    os::{
        fd::{BorrowedFd, FromRawFd, OwnedFd},
        unix::{
            ffi::OsStrExt,
            fs::{OpenOptionsExt, PermissionsExt},
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    time::Duration,
};
use system::Family;
pub use system::{
    Changes, FOLLOWS, Orphans, Table, Tree, fence, graphics, identity, launcher, machine, share_memory, start_key,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream, unix::pipe},
    process::{Child, Command},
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

/// A folder nobody but this user can look into.
pub fn private_folder(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// A file nobody but this user can read, there already or not. A link is refused, wherever it leads.
pub fn private_file(path: &Path) -> io::Result<fs::File> {
    let flags = rustix::fs::OFlags::NOFOLLOW.bits() as i32;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(flags)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(file)
}

/// Whether an open file is the one at this path, and has no other name.
pub fn is_only_name(file: &fs::File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(open), Ok(named)) = (file.metadata(), fs::symlink_metadata(path)) else { return false };
    open.nlink() == 1 && (open.dev(), open.ino()) == (named.dev(), named.ino())
}

/// A folder that is another one, elsewhere.
pub fn link_folder(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

/// A file that is another one, elsewhere.
pub fn link_file(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

/// Two folders beside one another change places. Nobody ever finds one missing, but on a disk that knows no exchange.
pub fn trade(one: &Path, other: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        if renameat_with(CWD, one, CWD, other, RenameFlags::EXCHANGE).is_ok() {
            return Ok(());
        }
    }

    let aside = other.with_extension("aside");
    fs::rename(one, &aside)?;
    fs::rename(other, one).inspect_err(|_| drop(fs::rename(&aside, one)))?;
    fs::rename(aside, other)
}

/// Whether this user may put things into a folder.
pub fn can_write(folder: &Path) -> bool {
    rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).is_ok()
}

/// Goes on as another program, in this very process. Comes back only with why it cannot.
pub fn turn_into(command: &mut std::process::Command) -> io::Error {
    command.exec()
}

/// Lets a file that Boite wrote be started.
pub fn make_program(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

/// How many bytes this user can still write where `path` is.
pub fn room(path: &Path) -> Option<u64> {
    let found = rustix::fs::statvfs(path).ok()?;
    Some(found.f_bavail * found.f_frsize)
}

/// A path as another program wrote it, whatever its bytes.
pub fn path_of(bytes: &[u8]) -> PathBuf {
    OsStr::from_bytes(bytes).into()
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
    UnixStream::connect(path).await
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

/// Starts the host so that nothing ends it with the core: its own session, no pipe back.
pub fn detached(program: &Path, dir: &Path) -> io::Result<()> {
    let log = fs::File::create(dir.join("host.log"))?;
    let mut command = std::process::Command::new(program);
    command.arg("host").arg(dir).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log).process_group(0);
    command.spawn().map(drop)
}

/// A child and everything it started, as one thing.
pub struct Group {
    family: Family,
    /// What asks its processes to end.
    polite: Signal,
}

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        let (child, family) = Family::spawn(command.process_group(0))?;
        Ok((child, Self { family, polite: Signal::TERM }))
    }

    /// Only a job of Windows can hold a group to it. Here the core looks, and ends what takes too much.
    pub fn limit(&self, _memory: Option<u64>) {}

    /// Asks it to end, and ends it if it has not after `grace`.
    pub fn kill(&self, grace: Duration) {
        self.family.signal(self.polite);
        let family = self.family.clone();
        tokio::spawn(async move {
            tokio::time::sleep(grace).await;
            family.end();
        });
    }

    /// Ends what is left of it, at once.
    pub fn end(&self) {
        self.family.end();
    }

    /// What it uses, or `None` where the system does not say.
    pub fn usage(&self, table: &Table) -> Option<Usage> {
        self.family.usage(table)
    }

    /// Its processes, as far as the system says.
    pub fn inside(&self, table: &Table) -> Vec<Process> {
        self.family.inside(table)
    }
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
            if tokio::time::timeout(Duration::from_secs(5), held).await == Ok(true) {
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
pub fn open(mut command: Command, size: Size, _memory: Option<u64>) -> io::Result<Started> {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    fcntl_setfd(&master, FdFlags::CLOEXEC)?;
    ioctl_fionbio(&master, true)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let screen = Screen(master.try_clone()?);
    screen.resize(size)?;
    let name = ptsname(&master, vec![])?;
    let slave = fs::File::options().read(true).write(true).open(name.to_str().map_err(io::Error::other)?)?;
    command.stdin(slave.try_clone()?).stdout(slave.try_clone()?).stderr(slave);
    // SAFETY: between fork and exec a child may only make system calls, and these are two. Its input is open.
    unsafe {
        command.pre_exec(|| {
            setsid()?;
            Ok(ioctl_tiocsctty(BorrowedFd::borrow_raw(0))?)
        });
    }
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
    let (child, group) = Group::spawn(&mut command)?;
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

pub fn exit(status: ExitStatus) -> Exit {
    Exit { code: status.code(), signal: status.signal() }
}
