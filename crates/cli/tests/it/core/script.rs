//! The programs of a test: a few lines of shell each.

use std::{
    env::consts::EXE_SUFFIX,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

/// Writes a program, and says where it is: `.exe` comes after its name on Windows. `$0` never has it.
pub fn script(path: &Path, text: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(EXE_SUFFIX);
    let path = PathBuf::from(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    leave(&path);
    fs::write(&path, program(text)).unwrap();
    host::make_program(&path).unwrap();
    path
}

/// Has a program take the place of another one, in one step where the system can.
pub fn replace(path: &Path, next: &Path) {
    if cfg!(windows) {
        leave(path);
    }
    fs::rename(next, path).unwrap();
}

/// A program that still runs keeps its file on Windows, and not its name.
fn leave(path: &Path) {
    static LEFT: AtomicU32 = AtomicU32::new(0);
    if fs::remove_file(path).is_err() {
        let _ = fs::rename(path, path.with_extension(format!("old-{}", LEFT.fetch_add(1, Relaxed))));
    }
}

/// What is in the file of a program.
pub fn program(text: &str) -> Vec<u8> {
    #[cfg(windows)]
    return [player(), b"\n#!/bin/sh\n", text.as_bytes()].concat();
    #[cfg(unix)]
    format!("#!/bin/sh\n{text}\n").into_bytes()
}

/// A path as a shell reads it on every system.
pub fn sh(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Windows starts no script. This program is before each one, and gives it to the shell of Git. It is built once.
#[cfg(windows)]
fn player() -> &'static [u8] {
    use std::{env, process, sync::OnceLock};
    static BUILT: OnceLock<Vec<u8>> = OnceLock::new();
    BUILT.get_or_init(|| {
        let git = host::locate("git").expect("Git is installed");
        let shell = git.ancestors().map(|folder| folder.join("usr/bin/sh.exe")).find(|shell| shell.is_file());
        let folder = env::temp_dir().join(format!("boite-player-{}", process::id()));
        fs::create_dir_all(&folder).unwrap();
        let made = process::Command::new("rustc")
            .args(["--edition=2024", "--crate-name=player", "--out-dir"])
            .arg(&folder)
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../cli/tests/it/core/player.rs"))
            .env("SHELL_OF_GIT", shell.expect("Git comes with a shell"))
            .status();
        assert!(made.unwrap().success());
        let built = fs::read(folder.join("player.exe")).unwrap();
        fs::remove_dir_all(folder).unwrap();
        built
    })
}
