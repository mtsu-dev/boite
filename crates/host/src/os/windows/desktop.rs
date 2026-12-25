//! A desktop of the person's session that no screen shows. The keyboard and the mouse never reach it.

use super::{
    checked,
    screen::{line, quoted},
    wide,
};
use crate::{command::locate, desktop::Way};
use anyhow::{Context, Result, bail};
use std::{
    env,
    io::{self, Write as _},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    process::Command,
    ptr::{null, null_mut},
    sync::mpsc::{Sender, channel},
    thread,
};
use windows_sys::Win32::{
    Foundation::GENERIC_ALL,
    System::{
        Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        StationsAndDesktops::{
            CloseDesktop, CreateDesktopW, GetProcessWindowStation, GetUserObjectInformationW, HDESK, OpenDesktopW,
            SetThreadDesktop, UOI_NAME,
        },
        Threading::{
            CreateProcessW, GetExitCodeProcess, INFINITE, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
            WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetMessageW, GetSystemMetrics, MSG, SM_CXSCREEN, SM_CYSCREEN, WS_POPUP,
    },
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

/// What runs there ends with the job of who started it.
pub fn clear(_mark: &str) {}

/// Only a Mac has programs that are folders.
pub fn app(_name: &str) -> Option<String> {
    None
}

pub fn hold(name: &str) -> Result<()> {
    let (tell, told) = channel();
    let name = name.to_string();
    thread::spawn(move || inhabit(&name, &tell));
    told.recv()??;
    // SAFETY: both only read.
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    println!("{width}x{height}");
    io::stdout().flush()?;
    io::copy(&mut io::stdin(), &mut io::sink())?;
    Ok(())
}

/// Makes a desktop with a window on it, says so, and answers for both until this process ends.
fn inhabit(name: &str, tell: &Sender<io::Result<()>>) {
    let _desktop = match peopled(name) {
        Ok(desktop) => desktop,
        Err(error) => return drop(tell.send(Err(error))),
    };
    let mut message = MSG::default();
    let _ = tell.send(Ok(()));
    // Whoever tells every window something waits for the answer of each.
    // SAFETY: the message is ours, and written before it is read.
    unsafe {
        while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&raw const message);
        }
    }
}

/// A desktop with a window that nobody sees, of this thread. Where there is no window at all, the system fails to list
/// them, and `agent-desktop` then turns to the desktop of the person.
fn peopled(name: &str) -> io::Result<Desktop> {
    let desktop = Desktop::create(name)?;
    let (class, none) = (wide("STATIC"), null_mut());
    // SAFETY: this thread has no other window, the desktop outlives the one it gets, and the class ends with a zero.
    unsafe {
        checked(SetThreadDesktop(desktop.0))?;
        let window = CreateWindowExW(0, class.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0, none, none, none, null());
        checked(i32::from(!window.is_null()))?;
    }
    Ok(desktop)
}

pub fn run(name: &str, program: &str, args: &[&str]) -> Result<i32> {
    // Held until the end, or a program that is alone here would lose it while it starts another.
    let _desktop = Desktop::open(name).with_context(|| format!("there is no desktop {name}"))?;
    let path = locate(program).unwrap_or_else(|| Path::new(program).into());
    let is_script =
        path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("cmd") || kind.eq_ignore_ascii_case("bat"));
    let line = if is_script {
        script(&path, args)?
    } else {
        let mut command = Command::new(path);
        command.args(args);
        line(&command)
    };
    let process = start(line, name).with_context(|| format!("{program} did not start"))?;
    let mut code = 0;
    // SAFETY: the handle is open.
    unsafe {
        WaitForSingleObject(process.as_raw_handle(), INFINITE);
        checked(GetExitCodeProcess(process.as_raw_handle(), &raw mut code))?;
    }
    Ok(code.cast_signed())
}

/// What starts a script, which `cmd` reads. A word is quoted for the program that gets it in the end, and what means
/// something to `cmd` is escaped twice: it reads the line, and again what the script passes on.
fn script(path: &Path, args: &[&str]) -> Result<Vec<u16>> {
    if !path.is_file() {
        bail!("there is no {}", path.display());
    }
    if args.iter().any(|arg| arg.contains(['\r', '\n'])) {
        bail!("a script takes no line breaks in its arguments; name the program it starts");
    }
    let escaped = |text: &str| {
        let each = text.chars().flat_map(|letter| {
            let means_something = r#"()[]%!^"`<>&|;, *?"#.contains(letter);
            means_something.then_some('^').into_iter().chain([letter])
        });
        each.collect::<String>()
    };
    let args = args.iter().map(|arg| escaped(&escaped(&quoted(arg))));
    let words: Vec<_> = [escaped(&path.to_string_lossy())].into_iter().chain(args).collect();
    let system = env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    Ok(wide(&format!(r#""{system}\System32\cmd.exe" /d /s /c "{}""#, words.join(" "))))
}

/// Starts it with the input, the outputs, the folder and the variables of this process, on a desktop of its station.
fn start(mut line: Vec<u16>, desktop: &str) -> io::Result<OwnedHandle> {
    let mut desktop = wide(desktop);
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
    use super::{Desktop, inhabit, run};
    use std::{env, fs, process, sync::mpsc::channel, thread};
    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM},
            System::StationsAndDesktops::EnumDesktopWindows,
        },
        core::BOOL,
    };

    #[test]
    fn a_hidden_desktop_is_never_without_a_window() {
        unsafe extern "system" fn next(_window: HWND, _more: LPARAM) -> BOOL {
            1
        }
        // SAFETY: the desktop is open, and nothing is handed on.
        let lists = |desktop: &Desktop| unsafe { EnumDesktopWindows(desktop.0, Some(next), 0) } != 0;
        let [empty, name] = ["empty", "held"].map(|kind| format!("boite-{kind}-{}", process::id()));
        assert!(!lists(&Desktop::create(&empty).unwrap()), "it is why the other one has a window");
        let (tell, told) = channel();
        let held = name.clone();
        thread::spawn(move || inhabit(&held, &tell));
        told.recv().unwrap().unwrap();
        assert!(lists(&Desktop::open(&name).unwrap()));
    }

    #[test]
    fn a_program_runs_on_a_hidden_desktop_and_its_code_comes_back() {
        let name = format!("boite-run-{}", process::id());
        assert!(run(&name, "cmd", &["/c", "exit 7"]).is_err(), "there is no such desktop yet");
        let _desktop = Desktop::create(&name).unwrap();
        assert_eq!(run(&name, "cmd", &["/c", "exit 7"]).unwrap(), 7);
        assert!(run(&name, "no-such-program", &[]).is_err());
        assert!(run(&name, "whatever.cmd", &[]).is_err());
    }

    #[test]
    fn a_script_gets_its_words_as_they_were_given() {
        let name = format!("boite-script-{}", process::id());
        let folder = env::temp_dir().join(&name).join("batch & tools");
        fs::create_dir_all(&folder).unwrap();
        let [script, reader, said, ran] = ["argv.cmd", "argv.ps1", "said", "ran"].map(|name| folder.join(name));
        fs::write(&reader, "[IO.File]::WriteAllLines(\"$PSScriptRoot\\said\", [string[]]$args)").unwrap();
        fs::write(&script, "@powershell -NoProfile -ExecutionPolicy Bypass -File \"%~dp0argv.ps1\" %*\r\n").unwrap();
        let more = format!("& echo ran> \"{}\"", ran.display());
        let words = ["a&b", "%PATH%", "x y", "say \"hi\"", "a\"&b", r"C:\dir\", "(p)|q<r>^!", &more];
        let _desktop = Desktop::create(&name).unwrap();
        assert_eq!(run(&name, script.to_str().unwrap(), &words).unwrap(), 0);
        let said = fs::read_to_string(said).unwrap();
        assert_eq!(said.lines().collect::<Vec<_>>(), words);
        assert!(!ran.exists(), "a word ran as a command");
        assert!(run(&name, script.to_str().unwrap(), &["two\nlines"]).is_err());
        fs::remove_dir_all(env::temp_dir().join(&name)).unwrap();
    }
}
