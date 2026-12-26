//! What the person chose in the app (theme, language, favourites, folds, texts
//! not sent yet), which only the web view's own storage holds. A copy goes to
//! `app-choices.json`, where a window without a web view can read it.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use tauri::{State, Webview};

use crate::browser;

/// More than a web view stores for one page, so only a wrong call goes over.
const LIMIT: usize = 32 * 1024 * 1024;

/// The file, one write at a time.
pub(crate) struct Choices(Mutex<PathBuf>);

impl Choices {
    pub(crate) fn in_directory(directory: &Path) -> Self {
        Self(Mutex::new(directory.join("app-choices.json")))
    }
}

/// Each choice as the page stores it: the text under its key, not read here.
#[derive(Serialize)]
struct File<'a> {
    version: u32,
    choices: &'a BTreeMap<String, String>,
}

fn write(path: &Path, choices: &BTreeMap<String, String>) -> Result<(), String> {
    let size: usize = choices.iter().map(|(key, value)| key.len() + value.len()).sum();
    if size > LIMIT {
        return Err(format!("the app's choices are {size} bytes: at most {LIMIT} are kept"));
    }
    let failed = |error: std::io::Error| format!("{} could not be saved: {error}", path.display());
    let text = serde_json::to_vec(&File { version: 1, choices }).map_err(|error| error.to_string())?;
    let temporary = path.with_extension("tmp");
    // The texts not sent yet are the person's own.
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&temporary).and_then(|mut file| file.write_all(&text).and_then(|()| file.sync_all())).map_err(failed)?;
    std::fs::rename(&temporary, path).map_err(failed)
}

/// Off the main thread: the file can be large and the disk slow.
#[tauri::command(async)]
pub(crate) fn remember_choices(webview: Webview, state: State<'_, Choices>, choices: BTreeMap<String, String>) -> Result<(), String> {
    browser::only_main(&webview)?;
    let path = state.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    write(&path, &choices).inspect_err(|error| crate::shell_log::warn("startup", "shell.choices", error.clone(), serde_json::json!({})))
}

#[cfg(test)]
mod tests {
    use super::{write, Choices, LIMIT};
    use std::collections::BTreeMap;

    #[test]
    fn the_choices_are_kept_as_the_page_stores_them() {
        let directory = std::env::temp_dir().join(format!("boite-choices-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let state = Choices::in_directory(&directory);
        let path = state.0.lock().unwrap().clone();
        let one = |value: &str| BTreeMap::from([("boite.theme".to_owned(), value.to_owned())]);
        write(&path, &one("light")).unwrap();
        write(&path, &one("{\"é\":\"\n\"}")).unwrap();
        let read: serde_json::Value = serde_json::from_slice(&std::fs::read(directory.join("app-choices.json")).unwrap()).unwrap();
        assert_eq!(read, serde_json::json!({ "version": 1, "choices": { "boite.theme": "{\"é\":\"\n\"}" } }));
        // A refused write leaves what was kept, and nothing beside it.
        assert!(write(&path, &one(&"a".repeat(LIMIT))).unwrap_err().contains("at most"));
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap(), read);
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
