//! What the window hands to the system: a file for the program that reads it, or the folder it is in.

use crate::{link::Link, store::News, texts::Text, words::Words};
use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const NOT_OPENED: Text = Text("This could not be opened. {}", "Impossible de l'ouvrir. {}");

/// What the program of the system only reads. An agent can have made the file: whatever is not among these could run, and
/// so could a document with macros. What a page runs stays in the browser, which keeps it from the files of the disk.
const READ: [&str; 60] = [
    "7z", "aac", "avi", "avif", "bmp", "bz2", "conf", "csv", "diff", "docx", "flac", "gif", "gz", "heic", "htm",
    "html", "ico", "ini", "jpeg", "jpg", "json", "jsonl", "lock", "log", "m4a", "m4v", "markdown", "md", "mkv", "mov",
    "mp3", "mp4", "oga", "ogg", "opus", "patch", "pdf", "png", "pptx", "rar", "rst", "srt", "svg", "tar", "tgz", "tif",
    "tiff", "toml", "tsv", "txt", "vtt", "wav", "webm", "webp", "xlsx", "xz", "yaml", "yml", "zip", "zst",
];

/// Whether the system has a way to give things to another program, which it lets the person choose.
pub const SENDS: bool = false;

/// Has it give this file, among the downloads by now, and a text.
pub const fn sends(_: &Path) {}
pub const fn says(_: &str) {}

/// Whether the system has what was saved at no place of the disk that the window can look at.
pub const fn keeps(_: &Path) -> bool {
    false
}

/// Where a file is, as a person knows it.
pub fn told(file: &Path) -> String {
    file.display().to_string()
}

/// What there is at a path of this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Nothing, or nothing that answers.
    Missing,
    /// A folder, or a file that is only read.
    Read,
    /// What could run, which a person is asked about first.
    Runs,
}

/// The folders that are programs on macOS.
const BUNDLES: [&str; 10] =
    ["action", "app", "appex", "bundle", "framework", "kext", "plugin", "prefpane", "workflow", "xpc"];

/// Looks at what is there, which can take seconds on a network drive. A path from no root would be read from wherever
/// the window was started, and one of a share would have this computer say who it is to another, unless the core of this
/// computer `found` it there.
pub fn kind(path: &Path, found: bool) -> Kind {
    let shares = !found && path.to_string_lossy().replace('\\', "/").starts_with("//");
    let known = Some(path).filter(|path| path.is_absolute() && !shares).and_then(|path| path.metadata().ok());
    let Some(known) = known else { return Kind::Missing };
    let is_folder = known.is_dir() && !(cfg!(target_os = "macos") && BUNDLES.contains(&&*ending(path)));
    if is_folder || reads(path) { Kind::Read } else { Kind::Runs }
}

/// Opens a folder, or a file that is only read. Any other is shown where it is: the person does the rest.
pub fn open(link: &Link, words: &'static Words, path: PathBuf) {
    away(link, words, move || if reads(&path) { opened(&path) } else { shown(&path) });
}

/// Opens it whatever it is: only once a person said so.
pub fn launch(link: &Link, words: &'static Words, path: PathBuf) {
    away(link, words, move || opened(&path));
}

/// The same for an address of another kind than a page.
pub fn address(link: &Link, words: &'static Words, address: String) {
    away(link, words, move || run(Command::new(OPENER).arg(address)).map(drop));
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

/// The ending of a name in small letters, as the system reads it: Windows drops the dots and the spaces at its end.
pub fn ending(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = if cfg!(windows) { name.trim_end_matches(['.', ' ']) } else { &*name };
    Path::new(name).extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Whether nothing of it runs when the system opens it.
fn reads(path: &Path) -> bool {
    let Ok(known) = path.metadata() else { return false };
    if known.is_dir() {
        // There a program is a folder.
        return !cfg!(target_os = "macos");
    }
    #[cfg(unix)]
    let marked = std::os::unix::fs::PermissionsExt::mode(&known.permissions()) & 0o111 != 0;
    // What is after two dots is another content of the same file.
    #[cfg(not(unix))]
    let marked = path.file_name().is_some_and(|name| name.to_string_lossy().contains(':'));
    // A link is opened as what it leads to, whose name can have another ending.
    !marked && !path.is_symlink() && READ.contains(&&*ending(path))
}

const OPENER: &str = if cfg!(windows) {
    "explorer"
} else if cfg!(target_os = "macos") {
    "open"
} else {
    "xdg-open"
};

/// A path as that of Windows reads it. A `\` before the last quote would take it in the name: only the root of a disk
/// keeps its own, and needs no quotes.
#[cfg(windows)]
fn quoted(path: &Path) -> String {
    let text = path.display().to_string();
    let bare = text.trim_end_matches(['\\', '/']);
    if bare.ends_with(':') { format!("{bare}\\") } else { format!("\"{bare}\"") }
}

#[cfg(windows)]
fn opened(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    // A comma outside of the quotes begins an order.
    run(Command::new(OPENER).raw_arg(quoted(path))).map(drop)
}

#[cfg(not(windows))]
fn opened(path: &Path) -> io::Result<()> {
    run(Command::new(OPENER).arg(path)).map(drop)
}

#[cfg(windows)]
fn shown(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    run(Command::new(OPENER).raw_arg(format!("/select,{}", quoted(path)))).map(drop)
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
    opened(path.parent().unwrap_or(path))
}

/// Whether it did what it was asked. That of Windows says no either way.
fn run(command: &mut Command) -> io::Result<bool> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|done| done.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    #[test]
    fn only_what_is_read_is_opened() {
        let folder = env::temp_dir().join(format!("boite-app-outside-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let mut wrong = Vec::new();
        for (name, opens) in [
            ("bikes.csv", true),
            ("Bikes.PDF", true),
            ("bikes.tar.gz", true),
            ("bikes", false),
            ("bikes.html", true),
            ("bikes.svg", true),
            ("bikes.hta", false),
            ("bikes.docm", false),
            ("bikes.msc", false),
            ("bikes.pdf.exe", false),
            ("bikes\u{202e}fdp.scr", false),
            ("bikes.pdf\u{202c}", false),
            ("bikes.settingcontent-ms", false),
        ] {
            let path = folder.join(name);
            fs::write(&path, "bikes").unwrap();
            if reads(&path) != opens {
                wrong.push(name);
            }
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(folder.join("bikes.html"), folder.join("page.pdf")).unwrap();
            if reads(&folder.join("page.pdf")) {
                wrong.push("a link to a page");
            }
        }
        if reads(&folder) == cfg!(target_os = "macos") || reads(&folder.join("gone.pdf")) {
            wrong.push("a folder");
        }
        fs::remove_dir_all(&folder).unwrap();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn what_is_there_is_known_before_it_is_opened() {
        let folder = env::temp_dir().join(format!("boite-app-kind-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        for name in ["bikes.csv", "bikes.exe"] {
            fs::write(folder.join(name), "bikes").unwrap();
        }
        let kinds = ["", "bikes.csv", "bikes.exe", "gone.csv"].map(|name| kind(&folder.join(name), false));
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(kinds, [Kind::Read, Kind::Read, Kind::Runs, Kind::Missing]);
        // From no root, or of a share.
        assert_eq!(["src", "//tmp", r"\\localhost\c$"].map(|path| kind(Path::new(path), false)), [Kind::Missing; 3]);
        // The drive of another system.
        assert_eq!(kind(Path::new(if cfg!(windows) { "/home" } else { "C:/" }), false), Kind::Missing);
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_is_named_without_its_last_sign() {
        let said = [r"N:\dev\pulls\", r"N:\", r"N:\a, b.txt"].map(|path| quoted(Path::new(path)));
        assert_eq!(said, [r#""N:\dev\pulls""#, r"N:\", r#""N:\a, b.txt""#]);
    }

    #[test]
    fn an_ending_is_read_as_the_system_does() {
        for (name, there, on_windows) in [("a.exe. .", "", "exe"), ("a.pdf ", "pdf ", "pdf"), ("a.PDF", "pdf", "pdf")] {
            assert_eq!(ending(Path::new(name)), if cfg!(windows) { on_windows } else { there }, "{name}");
        }
    }
}
