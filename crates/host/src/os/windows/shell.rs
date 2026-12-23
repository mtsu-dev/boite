//! The shells of Windows, and Git behind its launcher.

use crate::command::{locate, locate_program};
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Where Git for Windows keeps the program itself: x64 since 2.56, ARM64, x64 before, 32 bits.
const BUILDS: [&str; 4] = ["ucrt64", "clangarm64", "mingw64", "mingw32"];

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

/// The program to start for Git. What Git for Windows puts on `PATH` is a launcher, which is a process more for every
/// call.
pub fn git() -> PathBuf {
    static FOUND: Mutex<Option<PathBuf>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    // A new version of Git may have moved it.
    if found.as_ref().is_none_or(|git| !git.is_file()) {
        *found = locate_program("git").ok().map(behind);
    }
    found.clone().unwrap_or_else(|| "git".into())
}

/// Inside a shell of MSYS the launcher stays: Git finds its own tools by itself only outside of one.
fn behind(git: PathBuf) -> PathBuf {
    let root = git.parent().and_then(Path::parent).filter(|_| env::var_os("MSYSTEM").is_none());
    let program = root.and_then(|root| {
        BUILDS.iter().map(|build| root.join(build).join(r"bin\git.exe")).find(|program| program.is_file())
    });
    program.unwrap_or(git)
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

    #[test]
    fn git_is_started_without_its_launcher() {
        let root = env::temp_dir().join(format!("boite-git-{}", std::process::id()));
        let [launcher, program] = [r"cmd\git.exe", r"mingw64\bin\git.exe"].map(|name| root.join(name));
        for file in [&launcher, &program] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
        }
        assert_eq!(behind(launcher.clone()), launcher, "there is nothing else");
        fs::write(&program, "").unwrap();
        let expected = if env::var_os("MSYSTEM").is_some() { &launcher } else { &program };
        assert_eq!(&behind(launcher.clone()), expected);
        assert_eq!(behind(program.clone()), program);
        fs::remove_dir_all(root).unwrap();
    }
}
