//! ConPTY: a terminal with no window.

use super::{
    super::{Group, Started},
    checked, wide,
};
use crate::frame::{Exit, Size};
use crate::task::spawn_blocking;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs::File,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
    thread,
};
use tokio::process::Command;
use windows_sys::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::System::{
        Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole},
        Pipes::CreatePipe,
        SystemInformation::OSVERSIONINFOW,
        Threading::{
            CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT,
            GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
            PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

/// The terminal of a child, until it [closes](Self::close).
#[derive(Clone)]
pub struct Screen(Arc<Mutex<Option<HPCON>>>);

impl Screen {
    pub fn resize(&self, size: Size) -> io::Result<()> {
        match *self.0.lock().expect("no panic while held") {
            // SAFETY: it is open for as long as it is there.
            Some(console) => succeeded(unsafe { ResizePseudoConsole(console, coord(size)) }),
            None => Ok(()),
        }
    }

    /// Its console takes what is typed as it comes: nothing waits before a Ctrl+C.
    #[expect(clippy::unused_self, reason = "a terminal of the other systems has to be asked")]
    pub fn interrupts(&self) -> io::Result<impl Fn() -> bool + Send + Sync + use<>> {
        Ok(|| false)
    }

    /// The output ends only once this is done. On a thread of its own: some versions of Windows wait there until all
    /// of the output was read.
    fn close(&self) {
        if let Some(console) = self.0.lock().expect("no panic while held").take() {
            // SAFETY: it was taken, so nobody else closes it or uses it after.
            thread::spawn(move || unsafe { ClosePseudoConsole(console) });
        }
    }
}

/// Starts a child in a terminal of its own.
pub fn open(command: Command, size: Size) -> io::Result<Started> {
    let (typed, input) = pipe()?;
    let (output, shown) = pipe()?;
    let mut console: HPCON = 0;
    // SAFETY: the pipes are open, and the console has handles of its own once this is done.
    succeeded(unsafe {
        CreatePseudoConsole(coord(size), typed.as_raw_handle(), shown.as_raw_handle(), 0, &raw mut console)
    })?;
    let screen = Screen(Arc::new(Mutex::new(Some(console))));
    let started = start(command.as_std(), console).and_then(|(pid, process)| {
        let group = Group::new()?;
        group.take(process.as_raw_handle())?;
        Ok((pid, process, group))
    });
    let (pid, process, group) = started.inspect_err(|_| screen.close())?;
    let ending = screen.clone();
    Ok(Started {
        pid,
        group,
        input: Box::new(tokio::fs::File::from_std(File::from(input))),
        output: Box::new(tokio::fs::File::from_std(File::from(output))),
        errors: None,
        screen: Some(screen),
        exit: Box::pin(async move {
            let exit = spawn_blocking(move || wait(&process)).await.unwrap_or_default();
            ending.close();
            exit
        }),
    })
}

/// The end to read from and the end to write to.
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: both handles are new and ours when it succeeds.
    unsafe {
        checked(CreatePipe(&raw mut read, &raw mut write, null(), 0))?;
        Ok((OwnedHandle::from_raw_handle(read), OwnedHandle::from_raw_handle(write)))
    }
}

/// Starts it suspended, for its group to take it in.
fn start(command: &std::process::Command, console: HPCON) -> io::Result<(u32, OwnedHandle)> {
    let mut line = line(command);
    let environment = environment(command);
    let cwd = command.get_current_dir().map(|cwd| text(cwd.as_os_str()));
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of_val(&startup) as u32;
    // Without this, it would write where the host does.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    let mut size = 0;
    // SAFETY: with no list, it only says how large one is.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &raw mut size) };
    let mut list = vec![0_usize; size.div_ceil(size_of::<usize>())];
    startup.lpAttributeList = list.as_mut_ptr().cast();
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: the list has the size that was asked for, and it lives until the end of this function as do the texts,
    // which end with a zero. A console is passed by value where other attributes are passed by address. Both handles
    // are new and ours.
    unsafe {
        checked(InitializeProcThreadAttributeList(startup.lpAttributeList, 1, 0, &raw mut size))?;
        let (kind, length) = (PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, size_of::<HPCON>());
        let list = startup.lpAttributeList;
        checked(UpdateProcThreadAttribute(list, 0, kind, console as *const _, length, null_mut(), null()))?;
        checked(CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            environment.as_ptr().cast(),
            cwd.as_ref().map_or(null(), |cwd| cwd.as_ptr()),
            &raw const startup.StartupInfo,
            &raw mut started,
        ))?;
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok((started.dwProcessId, OwnedHandle::from_raw_handle(started.hProcess)))
    }
}

fn wait(process: &OwnedHandle) -> Exit {
    let mut code = 0;
    // SAFETY: the handle is open.
    let known = unsafe {
        WaitForSingleObject(process.as_raw_handle(), INFINITE);
        GetExitCodeProcess(process.as_raw_handle(), &raw mut code)
    };
    Exit { code: (known != 0).then_some(code as i32), signal: None }
}

fn text(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// The program and its arguments as one line, which it takes apart again by the rules of `CommandLineToArgvW`.
pub fn line(command: &std::process::Command) -> Vec<u16> {
    let word = |arg: &OsStr| {
        let arg = arg.to_string_lossy();
        if arg.is_empty() || arg.contains([' ', '\t', '"']) { quoted(&arg) } else { arg.into_owned() }
    };
    let all: Vec<_> = [command.get_program()].into_iter().chain(command.get_args()).map(word).collect();
    wide(&all.join(" "))
}

/// A word for those rules: a backslash counts only before a quote, and is doubled there.
pub fn quoted(word: &str) -> String {
    let (mut quoted, mut slashes) = (String::from('"'), 0);
    for letter in word.chars() {
        if letter == '"' {
            quoted += &"\\".repeat(slashes + 1);
        }
        slashes = if letter == '\\' { slashes + 1 } else { 0 };
        quoted.push(letter);
    }
    quoted + &"\\".repeat(slashes) + "\""
}

/// The variables of the host with those of the command over them, whose names have no case.
fn environment(command: &std::process::Command) -> Vec<u16> {
    let mut all: BTreeMap<_, _> =
        env::vars_os().map(|(name, value)| (name.to_ascii_uppercase(), (name, value))).collect();
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => all.insert(name.to_ascii_uppercase(), (name.into(), value.into())),
            None => all.remove(&name.to_ascii_uppercase()),
        };
    }
    let equals = u16::from(b'=');
    let each =
        all.values().flat_map(|(name, value)| name.encode_wide().chain([equals]).chain(value.encode_wide()).chain([0]));
    each.chain([0]).collect()
}

fn coord(Size { cols, rows }: Size) -> COORD {
    COORD { X: cols.cast_signed(), Y: rows.cast_signed() }
}

fn succeeded(result: i32) -> io::Result<()> {
    if result < 0 { Err(io::Error::from_raw_os_error(result)) } else { Ok(()) }
}

/// The build of Windows, which says how its ConPTY behaves.
pub fn conpty() -> Option<u32> {
    let mut version = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: the structure says its own size.
    unsafe { RtlGetVersion(&raw mut version) };
    Some(version.dwBuildNumber)
}
