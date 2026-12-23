//! `core.lock`, which makes a core the only one of its folder.
//!
//! The system holds it and lets go of it with the process, so none is ever stale. The file goes when its core ends, as
//! it does with the TypeScript core and the window: the installer of Windows takes one that stays for a core that
//! crashed, and looks for that core at each update.

use anyhow::{Result, bail};
use serde_json::json;
use std::{
    fs::{self, File},
    io::Write as _,
    path::{Path, PathBuf},
    process,
    time::Duration,
};
use tokio::time::{sleep, timeout};

pub struct Lock {
    file: File,
    path: PathBuf,
}

impl Lock {
    /// Makes this the only core of its folder. `last` is the process of the one before.
    pub async fn take(dir: &Path, last: Option<u32>) -> Result<Self> {
        let path = dir.join("core.lock");
        // A program that the last core was starting when it died holds it a moment longer.
        let free = async {
            loop {
                let file = File::options().write(true).create(true).truncate(false).open(&path)?;
                // Whoever had it may have taken the file away: another core would find a new one there, and hold that.
                if file.try_lock().is_ok() && is_at(&file, &path) {
                    return Ok::<_, std::io::Error>(file);
                }
                drop(file);
                sleep(Duration::from_millis(20)).await;
            }
        };
        let Ok(file) = timeout(Duration::from_secs(1), free).await else {
            bail!(
                "another core is already running on {}{}. Close it, or give this one another folder with BOITE_DATA_DIR.",
                dir.display(),
                last.map_or_else(String::new, |pid| format!(" (pid {pid})")),
            );
        };
        let mut lock = Self { file: file?, path };
        // For a core that has no other way to know who holds it, as those before this one.
        lock.file.set_len(0)?;
        write!(lock.file, "{}", json!({ "pid": process::id(), "osLock": true }))?;
        Ok(lock)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // While it is still held, or it could be the file of the next one.
        if is_at(&self.file, &self.path) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Whether the path still names this file.
#[cfg(unix)]
fn is_at(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let place = |about: fs::Metadata| (about.dev(), about.ino());
    file.metadata().and_then(|own| Ok(place(own) == place(fs::metadata(path)?))).unwrap_or(false)
}

#[cfg(windows)]
fn is_at(_: &File, path: &Path) -> bool {
    path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_core_at_a_time_and_no_file_once_it_ended() {
        let dir = std::env::temp_dir().join(format!("boite-lock-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        let first = Lock::take(&dir, None).await.unwrap();
        let refusal = Lock::take(&dir, Some(7)).await.err().unwrap().to_string();
        assert!(refusal.contains("already running") && refusal.contains("(pid 7)"), "{refusal}");

        // The one that waits has the file open while the first takes it away.
        let folder = dir.clone();
        let waits = tokio::spawn(async move { Lock::take(&folder, None).await });
        sleep(Duration::from_millis(100)).await;
        drop(first);
        let second = waits.await.unwrap().unwrap();
        assert!(Lock::take(&dir, None).await.is_err(), "it holds the file that others find");
        drop(second);
        assert!(!dir.join("core.lock").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
