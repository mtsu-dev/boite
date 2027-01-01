//! Whether the program that these tests play is the one of the sources. Cargo makes `boite` for the tests of its own
//! package, and these are in another: a command that names theirs alone would play the program of before the last edit,
//! and say nothing.

use std::{
    env,
    fs::{self, DirEntry, Metadata},
    io::{self, Write},
    path::{Path, PathBuf},
    process,
    sync::Once,
    time::SystemTime,
};

/// What the program is made of, as the key of `.github/actions/kept-core/action.yml` has it.
const SOURCES: [&str; 11] = [
    ".cargo/config.toml",
    "Cargo.lock",
    "Cargo.toml",
    "apps/shell/src-tauri/tauri.conf.json",
    "crates",
    "package.json",
    "packages/contracts/src",
    "packages/core/src",
    "packages/core/vendor",
    "packages/ui/src/lib/question-text.cases.json",
    "vendor/tinyasr",
];

/// What of those is in no program.
const APART: [&str; 5] = ["crates/app", "crates/it", "crates/page", "tests", "tests.rs"];

/// Ends the run, before its first core, when the program is missing or old.
pub fn check() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Whoever starts the tests without cargo, in a debugger or on another machine, brought the program they want.
        let Some(here) = env::var_os("CARGO_MANIFEST_DIR") else { return };
        let (here, built) = (Path::new(&here), Path::new(env!("CARGO_MANIFEST_DIR")));
        // They know their program by its whole path, and cargo builds nothing again in a folder that was copied.
        let wrong = if here == built {
            wrong(built.ancestors().nth(2).unwrap(), Path::new(env!("CARGO_BIN_EXE_boite")))
                .map(|wrong| format!("{wrong}: run `cargo it <filter>`, which builds it first"))
        } else {
            Some(format!("These tests are those of {}: touch crates/it/build.rs", built.display()))
        };
        if let Some(wrong) = wrong {
            // What a test prints is kept until it ends, and this one does not.
            let _ = writeln!(io::stderr(), "\n{wrong}.\n");
            process::exit(101);
        }
    });
}

/// Why not to play this program, if there is a reason.
fn wrong(root: &Path, program: &Path) -> Option<String> {
    let date = |file: &Path| file.metadata().and_then(|about| about.modified()).ok();
    let Some(made) = date(program) else { return Some(format!("There is no program {}", program.display())) };
    // Cargo leaves the program as it is after an edit that is not in it, and `crates/cli/tests/program.rs` says so.
    let known = date(&program.with_extension("built")).map_or(made, |known| known.max(made));
    let newer = SOURCES.iter().find_map(|source| {
        let source = root.join(source);
        newer(&source, &source.metadata().ok()?, known)
    })?;
    let source = newer.strip_prefix(root).unwrap_or(&newer);
    Some(format!("{} is newer than the program that these tests play", source.display()))
}

/// The first file in there that is newer than this. One that goes in the meantime is not.
fn newer(path: &Path, about: &Metadata, known: SystemTime) -> Option<PathBuf> {
    if APART.iter().any(|apart| path.ends_with(apart)) {
        return None;
    }
    if !about.is_dir() {
        return about.modified().is_ok_and(|date| date > known).then(|| path.into());
    }
    // Windows gives what it knows of a file with its name, and asking again would open thousands.
    let inside = |entry: DirEntry| newer(&entry.path(), &entry.metadata().ok()?, known);
    fs::read_dir(path).ok()?.flatten().find_map(inside)
}

#[test]
fn a_program_older_than_its_sources_is_not_played() {
    let folder = super::Folder::new();
    let root = folder.path();
    let write = |name: &str, minute: u64| {
        super::write(root, name, "x");
        let date = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(minute * 60);
        fs::File::options().append(true).open(root.join(name)).unwrap().set_modified(date).unwrap();
    };
    let program = root.join("target/a folder").join(format!("boite{}", env::consts::EXE_SUFFIX));
    let is_wrong = || wrong(root, &program).unwrap_or_default();
    assert!(is_wrong().starts_with("There is no program "), "{}", is_wrong());

    write(&format!("target/a folder/boite{}", env::consts::EXE_SUFFIX), 10);
    write("crates/core/src/chat/mod.rs", 10);
    assert_eq!(is_wrong(), "");
    // Those are in no program.
    for apart in ["crates/app/src/app.rs", "crates/cli/tests/it/todos.rs", "crates/core/src/chat/tests.rs", "README.md"]
    {
        write(apart, 11);
        assert_eq!(is_wrong(), "");
    }
    write("crates/core/src/chat/mod.rs", 12);
    let source = Path::new("crates").join("core").join("src").join("chat").join("mod.rs");
    assert_eq!(is_wrong(), format!("{} is newer than the program that these tests play", source.display()));
    // Cargo looked since, and the program is still that of the sources.
    write("target/a folder/boite.built", 13);
    assert_eq!(is_wrong(), "");
    write("packages/contracts/src/setting-help.ts", 14);
    assert!(is_wrong().contains("setting-help.ts"));
}
