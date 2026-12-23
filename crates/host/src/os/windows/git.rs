//! Git, and not the launcher that Git for Windows puts on the path: that one is a second process for every question.

use crate::command::locate;
use std::{
    env,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Where an install keeps git itself, the newest first.
const BUILDS: [&str; 4] = ["ucrt64", "clangarm64", "mingw64", "mingw32"];

/// The program to start for `git`. It is looked for again once it is gone, as after an update of Git.
pub fn git() -> PathBuf {
    static KNOWN: Mutex<PathBuf> = Mutex::new(PathBuf::new());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if !known.is_file() {
        // The launcher says where the programs are that git starts, and git does so itself except in a shell of MSYS.
        let is_shell = env::var_os("MSYSTEM").is_some_and(|system| !system.is_empty());
        let found = locate("git").unwrap_or_else(|| "git".into());
        let real = if is_shell { None } else { behind(&found) };
        *known = real.unwrap_or(found);
    }
    known.clone()
}

fn behind(launcher: &Path) -> Option<PathBuf> {
    let is = |path: &Path, names: &[&str]| {
        path.file_name().is_some_and(|name| names.iter().any(|wanted| name.eq_ignore_ascii_case(wanted)))
    };
    let folder = launcher.parent().filter(|folder| is(launcher, &["git.exe"]) && is(folder, &["cmd", "bin"]))?;
    let root = folder.parent()?;
    BUILDS.iter().map(|build| root.join(build).join("bin").join("git.exe")).find(|real| real.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_launcher_gives_way_to_the_newest_git_beside_it() {
        let root = env::temp_dir().join(format!("boite-git-{}", std::process::id()));
        let make = |path: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
            path
        };
        let (launcher, wrapper) = (make("cmd/git.exe"), make("cmd/git.cmd"));
        assert_eq!(behind(&launcher), None);
        let older = make("mingw64/bin/git.exe");
        assert_eq!(behind(&launcher).as_ref(), Some(&older));
        let newer = make("ucrt64/bin/git.exe");
        assert_eq!(behind(&launcher).as_ref(), Some(&newer));
        assert_eq!((behind(&newer), behind(&wrapper)), (None, None));
        fs::remove_dir_all(&root).unwrap();
    }
}
