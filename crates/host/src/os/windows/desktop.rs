//! A desktop of the person's session that no screen shows. The keyboard and the mouse never reach it.

use super::{checked, screen::line, wide};
use crate::{command::locate, desktop::Way};
use anyhow::{Context, Result, bail};
use std::{
    io::{self, Write as _},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::GENERIC_ALL,
    System::{
        Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        StationsAndDesktops::{
            CloseDesktop, CreateDesktopW, GetProcessWindowStation, GetUserObjectInformationW, HDESK, OpenDesktopW,
            UOI_NAME,
        },
        Threading::{
            CreateProcessW, GetExitCodeProcess, INFINITE, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
            WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN},
};

/// The only window station with screens. A service has another.
const STATION: &str = "WinSta0";

pub fn way() -> Result<Way, String> {
    let mut name = [0_u16; 64];
    let mut needed = 0;
    // SAFETY: the station is lent by the system, and the name is as long as it says.
    let known = unsafe {
        let station = GetProcessWindowStation();
        GetUserObjectInformationW(
            station.cast(),
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &raw mut needed,
        )
    };
    let end = name.iter().position(|letter| *letter == 0).unwrap_or(name.len());
    if known != 0 && String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case(STATION) {
        return Ok(Way::Hidden);
    }
    Err("Boite runs outside of the session of a person, as a service does, where there are no windows".into())
}

/// A desktop that is open here. It is there for as long as somebody has it open.
pub struct Desktop(pub HDESK);

impl Desktop {
    pub fn create(name: &str) -> io::Result<Self> {
        let name = wide(name);
        // SAFETY: the name ends with a zero, and the handle is new and ours.
        Self::opened(unsafe { CreateDesktopW(name.as_ptr(), null(), null_mut(), 0, GENERIC_ALL, null()) })
    }

    fn open(name: &str) -> io::Result<Self> {
        let name = wide(name);
        // SAFETY: the same.
        Self::opened(unsafe { OpenDesktopW(name.as_ptr(), 0, 0, GENERIC_ALL) })
    }

    fn opened(handle: HDESK) -> io::Result<Self> {
        if handle.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(handle)) }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: it is ours, and nobody has it any more.
        unsafe { CloseDesktop(self.0) };
    }
}

/// Only a Mac has programs that are folders.
pub fn app(_name: &str) -> Option<String> {
    None
}

pub fn hold(name: &str) -> Result<()> {
    let _desktop = Desktop::create(name)?;
    // SAFETY: both only read.
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    println!("{width}x{height}");
    io::stdout().flush()?;
    io::copy(&mut io::stdin(), &mut io::sink())?;
    Ok(())
}

pub fn run(name: &str, program: &str, args: &[&str]) -> Result<i32> {
    // Held until the end, or a program that is alone here would lose it while it starts another.
    let _desktop = Desktop::open(name).with_context(|| format!("there is no desktop {name}"))?;
    let path = locate(program).unwrap_or_else(|| Path::new(program).into());
    // Windows hands these to `cmd`, which reads what it likes in the arguments.
    if path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("cmd") || kind.eq_ignore_ascii_case("bat")) {
        bail!("{program} is a script; name the program it starts");
    }
    let mut command = Command::new(path);
    command.args(args);
    let process = start(&command, name).with_context(|| format!("{program} did not start"))?;
    let mut code = 0;
    // SAFETY: the handle is open.
    unsafe {
        WaitForSingleObject(process.as_raw_handle(), INFINITE);
        checked(GetExitCodeProcess(process.as_raw_handle(), &raw mut code))?;
    }
    Ok(code.cast_signed())
}

/// Starts it with the input, the outputs, the folder and the variables of this process, on a desktop of its station.
fn start(command: &Command, desktop: &str) -> io::Result<OwnedHandle> {
    let (mut line, mut desktop) = (line(command), wide(desktop));
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: the texts end with a zero and live until the end of this function. The handles of this process are lent,
    // and both of the new one are ours.
    unsafe {
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: desktop.as_mut_ptr(),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: GetStdHandle(STD_INPUT_HANDLE),
            hStdOutput: GetStdHandle(STD_OUTPUT_HANDLE),
            hStdError: GetStdHandle(STD_ERROR_HANDLE),
            ..Default::default()
        };
        checked(CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            0,
            null(),
            null(),
            &raw const startup,
            &raw mut started,
        ))?;
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok(OwnedHandle::from_raw_handle(started.hProcess))
    }
}

#[cfg(test)]
mod tests {
    use super::{Desktop, run};
    use std::process;

    #[test]
    fn a_program_runs_on_a_hidden_desktop_and_its_code_comes_back() {
        let name = format!("boite-run-{}", process::id());
        assert!(run(&name, "cmd", &["/c", "exit 7"]).is_err(), "there is no such desktop yet");
        let _desktop = Desktop::create(&name).unwrap();
        assert_eq!(run(&name, "cmd", &["/c", "exit 7"]).unwrap(), 7);
        assert!(run(&name, "no-such-program", &[]).is_err());
        assert!(run(&name, "whatever.cmd", &[]).unwrap_err().to_string().contains("is a script"));
    }
}
