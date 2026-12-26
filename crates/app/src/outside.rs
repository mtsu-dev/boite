//! What the window hands to the system: a file for the program that reads it, or the folder it is in.

use crate::{link::Link, store::News, texts::Text, words::Words};
use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const NOT_OPENED: Text = Text("This could not be opened. {}", "Impossible de l'ouvrir. {}");

/// Opening one of these runs it.
const PROGRAMS: [&str; 26] = [
    "app", "appimage", "bat", "cmd", "com", "command", "cpl", "desktop", "exe", "hta", "jar", "js", "jse", "lnk",
    "msi", "msix", "pif", "ps1", "py", "reg", "run", "scr", "sh", "url", "vbs", "wsf",
];

/// Opens a file or a folder as the system does. A program is only shown where it is: the person does the rest.
pub fn open(link: &Link, words: &'static Words, path: PathBuf) {
    away(link, words, move || if runs(&path) { shown(&path) } else { opened(&path.display().to_string()) });
}

/// The same for an address of another kind than a page.
pub fn address(link: &Link, words: &'static Words, address: String) {
    away(link, words, move || opened(&address));
}

/// Shows a file in its folder.
pub fn show(link: &Link, words: &'static Words, path: PathBuf) {
    away(link, words, move || shown(&path));
}

fn away(link: &Link, words: &'static Words, job: impl FnOnce() -> io::Result<()> + Send + 'static) {
    link.aside(move || match job() {
        Ok(()) => News::Done,
        Err(problem) => News::Refused(words.fill(NOT_OPENED, problem)),
    });
}

/// The ending of a name, in small letters.
pub fn ending(path: &Path) -> String {
    path.extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn runs(path: &Path) -> bool {
    #[cfg(unix)]
    let marked = {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|known| known.is_file() && known.permissions().mode() & 0o111 != 0)
    };
    #[cfg(not(unix))]
    let marked = false;
    marked || PROGRAMS.contains(&&*ending(path))
}

fn opened(what: &str) -> io::Result<()> {
    let opener = if cfg!(windows) { "explorer" } else { OPENER };
    run(Command::new(opener).arg(what)).map(drop)
}

const OPENER: &str = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };

#[cfg(windows)]
fn shown(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    run(Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display()))).map(drop)
}

#[cfg(target_os = "macos")]
fn shown(path: &Path) -> io::Result<()> {
    run(Command::new(OPENER).arg("-R").arg(path)).map(drop)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn shown(path: &Path) -> io::Result<()> {
    // The one way to have a file chosen in its folder. Where nobody answers to it, the folder is enough.
    let letter = |sign: u8| {
        let plain = sign.is_ascii_alphanumeric() || b"/._-~".contains(&sign);
        if plain { char::from(sign).to_string() } else { format!("%{sign:02X}") }
    };
    let address: String = path.display().to_string().bytes().map(letter).collect();
    let mut asks = Command::new("dbus-send");
    asks.args(["--session", "--print-reply", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1"]);
    asks.arg("org.freedesktop.FileManager1.ShowItems").arg(format!("array:string:file://{address}")).arg("string:");
    if run(&mut asks).is_ok_and(|done| done) {
        return Ok(());
    }
    opened(&path.parent().unwrap_or(path).display().to_string())
}

/// Whether it did what it was asked. That of Windows says no either way.
fn run(command: &mut Command) -> io::Result<bool> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|done| done.success())
}
