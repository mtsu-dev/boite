//! Windows.

mod awake;
mod changes;
pub mod computer;
pub mod desktop;
mod drive;
mod files;
mod firewall;
mod frames;
mod git;
mod gpus;
mod group;
mod keeper;
mod look;
pub mod machine;
mod processes;
mod sandbox;
mod screen;
mod shell;
mod sound;
mod tree;
pub mod view;

pub use awake::Awake;
pub use changes::Changes;
pub use drive::drive;
pub use files::{
    documents, hold, identity, identity_of, is_at, is_held, is_only_name, is_open, is_worked_in, new_file, open_file,
    open_up, real, stamp,
};
pub use firewall::{Firewall, adapters};
pub use git::git;
pub use group::{Group, METERS, Orphans, Table, traffic};
pub use keeper::Keeper;
pub use look::{look, look_at, make_file, open_itself};
pub use machine::{hostname, is_heard, room};
pub use processes::{FOLLOWS, end_process, programs};
pub use sandbox::{Walls, place};
pub use screen::{Screen, conpty, open};
pub use shell::{sandbox_path, shell};
pub use tree::Tree;

use super::{Wish, short_name};
use crate::frame::Exit;
use anyhow::{Context, Result};
use std::{
    env,
    ffi::OsString,
    fs, io,
    os::windows::{io::AsHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    ptr::null_mut,
    time::UNIX_EPOCH,
};
use tokio::{
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions},
    process::Command,
    signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown},
};
use windows_sys::Win32::{
    Foundation::{ERROR_PRIVILEGE_NOT_HELD, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, MAX_PATH, SetHandleInformation},
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    System::Console::{GetConsoleCP, SetConsoleCtrlHandler},
    System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode},
    System::LibraryLoader::LOAD_WITH_ALTERED_SEARCH_PATH,
    System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, DETACHED_PROCESS, GetCurrentProcess, GetProcessHandleCount,
    },
};

pub type Stream = NamedPipeClient;

/// Nothing here keeps conversations apart.
pub fn launcher() -> Option<&'static str> {
    None
}

/// Every program finds them by itself.
pub fn certificates() -> Option<String> {
    None
}

/// What the launcher of another system says of itself.
pub struct Report;

impl Report {
    pub fn open(_: &mut Command) -> io::Result<Self> {
        Ok(Self)
    }

    pub fn read(self) -> String {
        String::new()
    }
}

/// Quoted for Python, which is what reads it: a link holds `&`, and `cmd` would take what follows for a command.
pub const NO_BROWSER: &str = r#"'C:\Windows\System32\cmd.exe' /d /c exit 0 '"%s"'"#;

/// Only Linux is told that a file is not read again.
pub fn read_once(_: &fs::File) {}

/// The system does that well by itself.
pub fn share_memory() {}

/// And this.
pub fn give_back_memory() {}

/// Programs here do not read one.
pub fn name_locale() {}

/// The developer tools of a system that installs them apart, as only macOS does.
pub fn has_tools() -> bool {
    true
}

/// And only there does a program that needs them ask for them in a window.
pub fn hush_tools() {}

pub fn hushed() -> Option<(&'static str, Option<&'static str>)> {
    None
}

/// A library, with those beside it that it needs: without the flag Windows takes the ones of its own folder first, and
/// it has an older ONNX Runtime there.
///
/// # Safety
/// The library is one whose start may run in this process.
pub unsafe fn library(path: &Path) -> Result<libloading::Library, libloading::Error> {
    // SAFETY: the caller's promise.
    unsafe { libloading::os::windows::Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }.map(Into::into)
}

/// The system says when a process started, which is enough to know it again.
pub fn start_key() -> Option<String> {
    None
}

/// Nothing of this system keeps a program that runs others from the files of whoever started it.
pub fn fence(_fence: &super::Fence) -> Result<super::Fenced, String> {
    Err("dsh requires an OS boundary for credential isolation on this machine".into())
}

/// A folder nobody but this user can look into, as every folder of a profile is.
pub fn private_folder(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// Lets a file that Boite wrote be started: here its name is enough.
pub fn make_program(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// A file, there already or not. The folder it is in says who can read it.
pub fn private_file(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

/// Whether it is a file. The folder it is in says who can read it.
pub fn is_private_file(path: &Path) -> io::Result<bool> {
    Ok(fs::symlink_metadata(path)?.is_file())
}

/// A path as another program wrote it: programs that write bytes write UTF-8.
pub fn path_of(bytes: &[u8]) -> PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}

/// A path as paths are compared.
pub fn compared(path: &str) -> String {
    path.to_lowercase()
}

/// Waits until this process is asked to end: by a person at its console, who may close that, or by a machine that goes
/// off.
pub async fn told_to_end() -> Wish {
    let heard = "a console can be heard";
    let (mut machine, mut console) = (ctrl_shutdown().expect(heard), ctrl_close().expect(heard));
    let (mut key, mut other) = (ctrl_c().expect(heard), ctrl_break().expect(heard));
    tokio::select! {
        _ = machine.recv() => Wish::Restart,
        _ = console.recv() => Wish::Close,
        _ = key.recv() => Wish::Close,
        _ = other.recv() => Wish::Close,
    }
}

/// A folder that is another one, elsewhere: a junction, for a link takes rights that few people have.
pub fn link_folder(from: &Path, to: &Path) -> io::Result<()> {
    let mut command = std::process::Command::new("cmd");
    // `mklink` takes what follows a `/` for an option. Between quotes, or a name with an `&` would be a command of its
    // own.
    let quoted = |path: &Path| {
        let mut text = OsString::from("\"");
        text.push(path.components().collect::<PathBuf>());
        text.push("\"");
        text
    };
    command.args(["/d", "/c", "mklink", "/J"]).raw_arg(quoted(to)).raw_arg(quoted(from));
    command.creation_flags(CREATE_NO_WINDOW);
    let made = command.stdin(Stdio::null()).output()?;
    if made.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&made.stderr))) }
}

/// A file that is another one, elsewhere. Windows lets only an administrator do it, or a machine for developers.
pub fn link_file(from: &Path, to: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_file(from, to).map_err(|error| match error.raw_os_error() {
        Some(code) if code == ERROR_PRIVILEGE_NOT_HELD as i32 => io::Error::new(
            io::ErrorKind::Unsupported,
            "Windows refused a file symlink. Press Win+R, open ms-settings:developers, enable Developer Mode, then \
             retry in Boite.",
        ),
        _ => error,
    })
}

/// Two folders beside one another change places. Nothing may run in them.
pub fn trade(one: &Path, other: &Path) -> io::Result<()> {
    let aside = other.with_extension("aside");
    fs::rename(one, &aside)?;
    fs::rename(other, one).inspect_err(|_| drop(fs::rename(&aside, one)))?;
    fs::rename(aside, other)
}

/// Whether this user may put things into a folder. Only trying would tell here, so every folder counts.
pub fn can_write(folder: &Path) -> bool {
    folder.is_dir()
}

/// Goes on as another program, in a process of its own. Comes back only with why it cannot.
pub fn turn_into(command: &mut std::process::Command) -> io::Error {
    match command.spawn() {
        Ok(_) => std::process::exit(0),
        Err(error) => error,
    }
}

/// Pipes live in one namespace for the whole machine, so the name says which data folder this one serves.
fn pipe(dir: &Path) -> io::Result<String> {
    Ok(format!(r"\\.\pipe\boite-host-{}", short_name(dir)?))
}

/// Where the chat apps of this machine listen for what a person is doing.
pub fn chat_apps() -> Vec<PathBuf> {
    (0..10).map(|number| format!(r"\\.\pipe\discord-ipc-{number}").into()).collect()
}

/// There was no such program here: an agent ended with its core.
pub fn keepers() -> PathBuf {
    env::temp_dir()
}

/// Speaks to a program that listens at a path of its own.
pub async fn dial(path: &Path) -> io::Result<Stream> {
    ClientOptions::new().open(path)
}

pub async fn connect(dir: &Path) -> io::Result<Stream> {
    ClientOptions::new().open(pipe(dir)?)
}

/// Where the core finds the host.
pub struct Listener {
    name: String,
    next: NamedPipeServer,
}

impl Listener {
    pub fn bind(dir: &Path) -> Result<Self> {
        let name = pipe(dir)?;
        let next = instance(&name, true).with_context(|| format!("could not listen on {name}"))?;
        Ok(Self { name, next })
    }

    pub async fn accept(&mut self) -> io::Result<NamedPipeServer> {
        self.next.connect().await?;
        let next = instance(&self.name, false)?;
        Ok(std::mem::replace(&mut self.next, next))
    }
}

/// A pipe that only its owner may open. By default everybody on the machine may read one.
fn instance(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let mut security = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, ..Default::default() };
    let text = wide("D:P(A;;GA;;;OW)");
    // SAFETY: the text ends with a zero, and the system writes the address of what it allocates in a field that is ours.
    let made = unsafe {
        let descriptor = &raw mut security.lpSecurityDescriptor;
        ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, descriptor, null_mut())
    };
    checked(made)?;
    // SAFETY: the attributes are complete and outlive the call, and what was allocated is freed once, after it.
    unsafe {
        let options = ServerOptions::new().first_pipe_instance(first).clone();
        let pipe = options.create_with_security_attributes_raw(name, (&raw mut security).cast());
        LocalFree(security.lpSecurityDescriptor);
        pipe
    }
}

/// Only a Mac plays an iPhone.
pub const SIMULATORS: bool = false;

/// Where Android Studio puts its tools.
pub fn android_sdk() -> Option<PathBuf> {
    let programs = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    Some(programs.or_else(|| Some(env::home_dir()?.join(r"AppData\Local")))?.join(r"Android\Sdk"))
}

/// The browsers this system may have, the one that updates itself first. Edge comes with Windows.
pub fn browsers() -> Vec<PathBuf> {
    let programs = [
        r"Google\Chrome\Application\chrome.exe",
        r"Microsoft\Edge\Application\msedge.exe",
        r"Chromium\Application\chrome.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
    ];
    let folders =
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].map(|name| env::var_os(name).map(PathBuf::from));
    programs.iter().flat_map(|program| folders.iter().flatten().map(move |folder| folder.join(program))).collect()
}

/// What has a browser draw on the graphics card. It chooses well by itself here.
pub fn graphics() -> Option<&'static [&'static str]> {
    Some(&[])
}

/// Text as the system takes it.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What a function of the system says with a `BOOL`.
fn checked(done: i32) -> io::Result<()> {
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The output of this process. Here whoever reads it finds its end only with that of the process.
pub fn take_output() -> io::Result<fs::File> {
    Ok(io::stdout().as_handle().try_clone_to_owned()?.into())
}

/// What the core and the host do first, for themselves and all they start.
pub fn begin() {
    own_output();
    // One that lacks a library, or breaks, ends and says so with its code. By default Windows opens a window for that,
    // and the program waits for whoever closes it.
    // SAFETY: it only sets a number of this process.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX) };
    // What a script starts in its background ignores Ctrl+C, and so would every terminal of a Boite started like that.
    // A core with a console goes on ignoring it: the one who started it asked for that.
    // SAFETY: they only read and set numbers of this process.
    unsafe {
        if GetConsoleCP() == 0 {
            SetConsoleCtrlHandler(None, 0);
        }
    }
}

#[cfg(test)]
pub fn error_mode() -> u32 {
    // SAFETY: it only reads a number of this process.
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::GetErrorMode() }
}

/// Keeps the output of this process its own, and whatever else its parent had it inherit: whoever reads that to its end
/// waits for the end of this process alone, and not for what it leaves behind.
fn own_output() {
    let mut left = 0;
    // SAFETY: the handle always stands for this process.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut left) };
    // Their numbers are the multiples of four, nearly without a gap.
    for own in (4_usize..1 << 16).step_by(4) {
        if left == 0 {
            break;
        }
        // SAFETY: one that is not there is refused, and a program that is to write to it gets a copy.
        left -= u32::from(unsafe { SetHandleInformation(own as HANDLE, HANDLE_FLAG_INHERIT, 0) } != 0);
    }
}

/// Starts the host so that nothing ends it with the core: no console, no pipe back, and out of the job the core may be
/// in, where that job allows it. Gives its process.
pub fn detached(program: &Path, dir: &Path) -> io::Result<Option<std::process::Child>> {
    let own = copy(program, &dir.join("host"));
    let start = |flags| {
        let log = fs::File::create(dir.join("host.log"))?;
        let mut command = std::process::Command::new(own.as_deref().unwrap_or(program));
        command.arg("host").arg(dir).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
        command.creation_flags(flags).spawn().map(Some)
    };
    // Not in a group of its own: such a process ignores Ctrl+C, and so does all that it starts, terminals too.
    start(DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(DETACHED_PROCESS))
}

/// The program under a name of its own in `folder`. Windows replaces no file that runs, and the host runs on while an
/// installer replaces the core: from a copy it holds none of the files of that installation.
fn copy(program: &Path, folder: &Path) -> io::Result<PathBuf> {
    let about = fs::metadata(program)?;
    let written = about.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let copy = folder.join(format!("boite-host-{:x}-{written:x}.exe", about.len()));
    // Windows starts nothing whose path is longer than that.
    if copy.as_os_str().len() >= MAX_PATH as usize {
        return Err(io::ErrorKind::InvalidFilename.into());
    }
    fs::create_dir_all(folder)?;
    // The copies of other versions. Windows keeps the one that still runs.
    for older in fs::read_dir(folder)?.flatten().filter(|file| file.path() != copy) {
        let _ = fs::remove_file(older.path());
    }
    if !copy.is_file() {
        let half = copy.with_extension("half");
        fs::copy(program, &half)?;
        fs::rename(half, &copy)?;
    }
    Ok(copy)
}

/// The files a program of that name can be.
pub fn names(program: &str) -> impl Iterator<Item = String> + use<> {
    let endings = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let program = program.to_string();
    let named = Path::new(&program).extension().is_some().then(|| program.clone());
    let endings: Vec<_> = endings.split(';').map(|ending| format!("{program}{}", ending.to_lowercase())).collect();
    named.into_iter().chain(endings)
}

pub fn is_program(path: &Path) -> bool {
    path.is_file()
}

/// Whether another program has to read it to start it.
pub fn is_script(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    matches!(&*ending, "cmd" | "bat" | "ps1")
}

pub fn exit(status: ExitStatus) -> Exit {
    Exit { code: status.code(), signal: None }
}
