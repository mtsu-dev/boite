//! What the window did, a line each in `logs/shell.0.ndjson`, as the desktop app before it: the core shows them beside its
//! own, and the checks of a package wait for them.

use api::Time;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    process,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

/// How long the first file gets before it makes place, and how many are kept.
const MOST: u64 = 1 << 20;
const FILES: usize = 4;

/// Writes one down. A folder that takes nothing keeps nobody from working.
pub fn note(folder: &Path, what: (&str, &str), message: &str, data: Value) {
    write(folder, "info", what, message, data);
}

/// The same for what went wrong.
pub fn fault(folder: &Path, what: (&str, &str), message: &str, data: Value) {
    write(folder, "error", what, message, data);
}

fn write(folder: &Path, level: &str, (source, event): (&str, &str), message: &str, data: Value) {
    // A page writes no log on the computer it is on.
    if cfg!(target_arch = "wasm32") {
        return;
    }
    static RUN: OnceLock<String> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let run = RUN.get_or_init(|| format!("{:x}-{:x}", Time::now().0, process::id()));
    let line = json!({
        "id": format!("{run}:{}", NEXT.fetch_add(1, Relaxed)), "runId": run, "at": Time::now(), "level": level,
        "origin": "shell", "source": source, "event": event, "message": message, "data": data,
    });
    let _ = add(&folder.join("logs"), &format!("{line}\n"));
}

fn add(folder: &Path, line: &str) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let file = |nth: usize| folder.join(format!("shell.{nth}.ndjson"));
    if fs::metadata(file(0)).is_ok_and(|first| first.len() > MOST) {
        for nth in (1..FILES).rev() {
            let _ = fs::rename(file(nth - 1), file(nth));
        }
    }
    File::options().create(true).append(true).open(file(0))?.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_one_makes_place_for_the_next() {
        let folder = std::env::temp_dir().join(format!("boite-diary-{}", process::id()));
        let logs = folder.join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("shell.0.ndjson"), vec![b'\n'; MOST as usize + 1]).unwrap();
        note(&folder, ("core", "shell.core.attached"), "attached", json!({ "pid": 7 }));
        note(&folder, ("core", "shell.core.attached"), "attached", json!({ "pid": 8 }));
        assert_eq!(fs::metadata(logs.join("shell.1.ndjson")).unwrap().len(), MOST + 1);
        let text = fs::read_to_string(logs.join("shell.0.ndjson")).unwrap();
        let lines: Vec<api::logs::Record> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].id != lines[1].id && lines[0].run_id == lines[1].run_id);
        fs::remove_dir_all(folder).unwrap();
    }
}
