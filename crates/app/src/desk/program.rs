//! The program that is a core, and what it says when it does not start.

use super::parts::Parts;
use std::{
    env, fs,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
};
use tokio::process::{Child, Command};

/// Where what a core prints goes: it outlives the window that would read it.
const OUTPUT: &str = "core-output.log";
/// How much of that is kept from one start to the next.
const KEPT: u64 = 8 << 20;
/// How many of its last lines say why it did not start.
const LINES: usize = 20;

/// The one that `BOITE_CORE` names, or the one beside this program: a package calls it `boite-core`.
pub fn beside() -> Option<PathBuf> {
    let named = env::var_os("BOITE_CORE").filter(|named| !named.is_empty()).map(PathBuf::from);
    let program = env::current_exe().ok()?;
    let beside =
        ["boite-core", "boite"].map(|name| program.with_file_name(format!("{name}{}", env::consts::EXE_SUFFIX)));
    named.map_or(beside.to_vec(), |named| vec![named]).into_iter().find(|program| program.is_file())
}

/// A core of this folder, which goes on when the window closes. Also where what it prints begins.
pub fn start(program: &Path, folder: &Path) -> io::Result<(Child, u64)> {
    fs::create_dir_all(folder)?;
    let path = folder.join(OUTPUT);
    if fs::metadata(&path).is_ok_and(|log| log.len() > KEPT) {
        fs::remove_file(&path)?;
    }
    let log = File::options().create(true).append(true).open(path)?;
    let begins = log.metadata()?.len();
    let parts = Parts::of(program, folder)?;
    let mut command = Command::new(&parts.core);
    parts.tell(&mut command);
    // The core that has its own program takes no word for it.
    if !program.file_stem().is_some_and(|name| name.to_string_lossy().starts_with("boite-core")) {
        command.arg("core");
    }
    command.arg("--data-dir").arg(folder).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    // What ends the window from its terminal is not for the core.
    #[cfg(unix)]
    {
        super::session::give(&mut command);
        command.process_group(0);
    }
    // No console opens for it.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    Ok((command.spawn()?, begins))
}

/// Why a core ended before it answered: its own line, or the last ones of what it printed.
pub fn why(folder: &Path, begins: u64, status: ExitStatus) -> String {
    let mut printed = Vec::new();
    let read = File::open(folder.join(OUTPUT)).and_then(|mut log| {
        log.seek(SeekFrom::Start(begins))?;
        log.take(64 << 10).read_to_end(&mut printed)
    });
    let printed = String::from_utf8_lossy(&printed);
    let lines: Vec<_> = printed.lines().filter(|line| !line.trim().is_empty()).collect();
    if let Some(own) = lines.iter().rev().find_map(|line| line.strip_prefix("boite-core: ")) {
        return own.into();
    }
    let last = lines[lines.len().saturating_sub(LINES)..].join("\n");
    let ended = format!("the core exited ({status}) before it was ready");
    if read.is_err() || last.is_empty() { ended } else { format!("{ended}: {last}") }
}
