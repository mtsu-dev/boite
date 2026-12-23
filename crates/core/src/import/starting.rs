//! `core.starting.json`, for the desktop app: it gives a core a minute to serve, and more for as long as this file says
//! what that core is at. The file names the process, since it stays where one died.

use crate::{
    disk::write_private,
    error::{Result, log},
};
use api::Time;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process,
};

pub struct Starting(PathBuf);

impl Starting {
    /// This core takes over a journal of so many `bytes`, until this is dropped.
    pub fn say(folder: &Path, bytes: u64) -> Result<Self> {
        let said = json!({ "pid": process::id(), "phase": "importing", "startedAt": Time::now(), "bytes": bytes,
            "startKey": host::start_key() });
        let path = folder.join("core.starting.json");
        write_private(&path, said.to_string().as_bytes())?;
        Ok(Self(path))
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0) {
            log!("import: the file for the desktop app stays: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn it_is_there_for_as_long_as_the_work() {
        let folder = std::env::temp_dir().join(format!("boite-starting-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("core.starting.json");
        let starting = Starting::say(&folder, 27).unwrap();
        // The names that the desktop app reads: `local_core/starting.rs`.
        let said = serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            (&said["pid"], &said["bytes"], &said["phase"]),
            (&json!(process::id()), &json!(27), &json!("importing"))
        );
        assert!(said["startedAt"].as_i64().is_some_and(|at| at > 0));
        drop(starting);
        assert!(!file.exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
