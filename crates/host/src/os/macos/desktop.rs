//! A Mac has one desktop for its person. An app of an agent opens there, behind the one in front.

use super::processes::{APP, processes, program, started_with};
use crate::{command::locate, desktop::Way, os::real};
use anyhow::{Context, Result, bail};
use rustix::process::{Pid, Signal, kill_process, test_kill_process};
use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant},
};
use tokio::{
    process::{Child, Command},
    runtime, select,
    signal::unix::{SignalKind, signal},
    time::sleep,
};

/// Where a name finds an app.
const FOLDERS: [&str; 4] =
    ["/Applications", "/System/Applications", "/System/Applications/Utilities", "/Applications/Utilities"];
const INSIDE: &str = "/Contents/MacOS/";
/// How long an app has to show, and how long it has to end: less than what the [host](crate::Host::kill) gives.
const SOON: Duration = Duration::from_secs(5);
const GRACE: Duration = Duration::from_millis(1500);
/// The system says neither when an app shows nor when it ends to one that is not its parent.
const EACH: Duration = Duration::from_millis(100);

pub fn way() -> Result<Way, String> {
    Ok(Way::Behind)
}

pub fn hold(_name: &str) -> Result<()> {
    bail!("only Windows has hidden desktops")
}

/// An app that shows there ends with who opened it.
pub fn clear(_mark: &str) {}

/// The program of an app: of `TextEdit`, of the path of its folder, or its own.
pub fn app(name: &str) -> Option<String> {
    if name.contains(&format!(".app{INSIDE}")) {
        return Some(name.into());
    }
    let folder = if name.trim_end_matches('/').ends_with(".app") {
        name.trim_end_matches('/').to_string()
    } else if name.contains('/') || locate(name).is_some() {
        return None;
    } else {
        FOLDERS.iter().map(|folder| format!("{folder}/{name}.app")).find(|path| Path::new(path).exists())?
    };
    // What cannot be read has the name of its folder, as most have.
    let about = fs::read_to_string(format!("{folder}/Contents/Info.plist")).unwrap_or_default();
    let named = about.split_once("<key>CFBundleExecutable</key>").and_then(|(_, rest)| {
        let (name, _) = rest.trim_start().strip_prefix("<string>")?.split_once("</string>")?;
        Some(name)
    });
    let own = Path::new(&folder).file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    Some(format!("{folder}{INSIDE}{}", named.unwrap_or(&own)))
}

/// Opens an app, says its number, and stays until it ended. Only the system may start those of Apple, so `open` asks
/// it to: `-n` for a copy beside that of the person, `-g` behind what they do, `-W` to end with it.
pub fn run(_name: &str, app: &str, args: &[&str]) -> Result<i32> {
    let (folder, _) = app.split_once(INSIDE).context("only an app opens there")?;
    // The host finds an app that has it, whoever its parent is: this process leads its group.
    let mark = format!("{APP}={}", process::id());
    let mut open = Command::new("/usr/bin/open");
    open.args(["-n", "-g", "-W", "--env", &mark, "-a", folder]).kill_on_drop(true);
    if !args.is_empty() {
        open.arg("--args").args(args);
    }
    runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let mut asked = signal(SignalKind::terminate())?;
        let file = real(app).with_context(|| format!("there is no {app}"))?;
        let mut open = open.spawn().context("open did not start")?;
        let opened = Opened { file, mark, by: open.id().unwrap_or_default() };
        let pid = select! {
            pid = opened.find() => pid,
            // It may be asked to end while the system still starts the app.
            _ = asked.recv() => return end(opened.find().await).map(|()| 0),
            code = ended(&mut open) => return code,
        };
        let pid = pid.with_context(|| format!("{app} did not show after {} s", SOON.as_secs()))?;
        println!("{}", pid.as_raw_pid());
        io::stdout().flush()?;
        select! {
            code = ended(&mut open) => code,
            _ = asked.recv() => end(Some(pid)).map(|()| 0),
        }
    })
}

async fn ended(open: &mut Child) -> Result<i32> {
    Ok(open.wait().await?.code().unwrap_or(1))
}

/// An app that `open` asked for.
struct Opened {
    file: PathBuf,
    mark: String,
    by: u32,
}

impl Opened {
    async fn find(&self) -> Option<Pid> {
        let since = Instant::now();
        while since.elapsed() < SOON {
            let pids = processes().into_iter().map(|process| process.pid);
            let mut copies = pids.filter(|pid| program(*pid).as_ref() == Some(&self.file));
            if let Some(found) = copies.find(|pid| self.is_it(*pid)) {
                return Some(found);
            }
            sleep(EACH).await;
        }
        None
    }

    /// Whether it is this copy: the person may open another at the same time.
    fn is_it(&self, pid: Pid) -> bool {
        let (_, variables) = started_with(pid).unwrap_or_default();
        if variables.contains(&self.mark) {
            return true;
        }
        // The variables of an app of Apple are told to nobody, but who asked for it is: `"LSParentASN"=ASN:0x1-0xd1e:`
        // has the number of that process.
        let asked = process::Command::new("/usr/bin/lsappinfo")
            .args(["info", "-only", "LSParentASN", &pid.as_raw_pid().to_string()])
            .output();
        asked.is_ok_and(|said| String::from_utf8_lossy(&said.stdout).trim_end().ends_with(&format!("-{:#x}:", self.by)))
    }
}

/// Asks an app to end, and ends it if it does not.
fn end(app: Option<Pid>) -> Result<()> {
    let Some(pid) = app else { return Ok(()) };
    let since = Instant::now();
    let mut lives = kill_process(pid, Signal::TERM).is_ok();
    while lives && since.elapsed() < GRACE {
        thread::sleep(EACH);
        lives = test_kill_process(pid).is_ok();
    }
    if lives {
        let _ = kill_process(pid, Signal::KILL);
    }
    Ok(())
}
