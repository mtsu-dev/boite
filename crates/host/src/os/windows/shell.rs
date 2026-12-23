//! The shells of Windows.

use crate::command::locate;
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// The shell of this user, and what it is started with.
pub fn shell() -> (PathBuf, Vec<String>) {
    match locate("pwsh").or_else(|| locate("powershell")) {
        Some(shell) => (shell, vec!["-NoLogo".into()]),
        None => (env::var_os("ComSpec").map_or_else(|| "cmd.exe".into(), PathBuf::from), vec![]),
    }
}

/// What `PATH` has to be for an agent that runs its commands in the sandbox of Windows, when it cannot stay as it is. A
/// PowerShell of the Store does not start in there (`CreateProcessAsUserW failed: 5`), and an agent that finds none
/// takes the one that comes with Windows, which does.
pub fn sandbox_path(path: &OsStr) -> Option<String> {
    let is_of_store = |folder: &Path| folder.iter().any(|part| part.eq_ignore_ascii_case("WindowsApps"));
    // What the Store puts there is a link that only starts: it has no file to look at.
    let has_shell = |folder: &PathBuf| folder.join("pwsh.exe").symlink_metadata().is_ok();
    env::split_paths(path).find(has_shell).filter(|folder| is_of_store(folder))?;
    let others = env::split_paths(path).filter(|folder| !is_of_store(folder));
    Some(env::join_paths(others).ok()?.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_shell_of_the_store_is_no_shell_of_a_sandbox() {
        let root = env::temp_dir().join(format!("boite-store-{}", std::process::id()));
        let [store, own, tools] = ["WindowsApps", "PowerShell", "Tools"].map(|name| root.join(name));
        for folder in [&store, &own, &tools] {
            fs::create_dir_all(folder).unwrap();
        }
        let path = |folders: &[&PathBuf]| env::join_paths(folders).unwrap();
        assert_eq!(sandbox_path(&path(&[&store, &tools])), None, "it has no shell");
        fs::write(store.join("pwsh.exe"), "").unwrap();
        let without = sandbox_path(&path(&[&tools, &store])).unwrap();
        assert_eq!(Path::new(&without), tools);
        fs::write(own.join("pwsh.exe"), "").unwrap();
        assert_eq!(sandbox_path(&path(&[&own, &store])), None, "the first one starts");
        fs::remove_dir_all(root).unwrap();
    }
}
