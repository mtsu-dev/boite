//! What the cores of a test say of their work. A job of GitHub keeps 38,000 lines, and those of every test are more: only
//! a test that fails or hangs shows its own.

use super::{Core, Folder, PATIENCE};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{RecvTimeoutError, Sender, channel},
    thread,
    time::Duration,
};

/// Enough lines to see what led to it.
const LAST: usize = 300;
/// Longer than any test takes.
const HANGS: Duration = PATIENCE.saturating_mul(4);

pub struct Story {
    file: PathBuf,
    /// Whoever waits for a test that hangs hears that it is over.
    _over: Sender<()>,
}

impl Story {
    /// The one of the test that runs, in a file beside its folder.
    pub fn beside(folder: &Path) -> Self {
        let file = folder.with_extension("said");
        let (test, said) = (thread::current().name().unwrap_or_default().to_string(), file.clone());
        let (_over, over) = channel::<()>();
        thread::spawn(move || {
            if over.recv_timeout(HANGS) == Err(RecvTimeoutError::Timeout) {
                // What a test prints is only shown once it ends.
                let _ = io::stderr().write_all(format!("\n{test} hangs. {}", last(&said)).as_bytes());
            }
        });
        Self { file, _over }
    }

    /// Where a core goes on with it.
    pub fn open(&self) -> File {
        File::options().create(true).append(true).open(&self.file).unwrap()
    }
}

impl Drop for Story {
    fn drop(&mut self) {
        if thread::panicking() {
            print!("{}", last(&self.file));
        }
        // What a core does by itself fails without a word to the test.
        let said = String::from_utf8_lossy(&fs::read(&self.file).unwrap_or_default()).into_owned();
        let _ = fs::remove_file(&self.file);
        let walk = said.lines().find(|line| line.contains(": walks a large table: "));
        assert!(walk.is_none() || thread::panicking(), "crates/core/src/store/walks.rs: {}", walk.unwrap_or_default());
    }
}

fn last(said: &Path) -> String {
    let said = String::from_utf8_lossy(&fs::read(said).unwrap_or_default()).into_owned();
    let lines: Vec<_> = said.lines().collect();
    let last = lines[lines.len().saturating_sub(LAST)..].join("\n");
    format!("The end of the {} lines that its cores said:\n{last}\n", lines.len())
}

#[test]
fn only_a_test_that_fails_shows_what_its_core_said() {
    let said = |test: &str| {
        let mut command = Command::new(std::env::current_exe().unwrap());
        let ran = command.args(["--include-ignored", "--exact", test]).output().unwrap();
        (ran.status.success(), String::from_utf8([ran.stdout, ran.stderr].concat()).unwrap())
    };
    let (passed, all) = said("core::a_stranger_is_turned_away");
    assert!(passed && !all.contains(" started on "), "{all}");
    let (passed, all) = said("core::story::it_fails");
    assert!(!passed && all.contains(" started on ") && all.contains("on purpose"), "{all}");
}

#[tokio::test]
#[ignore = "it is what the test above starts"]
async fn it_fails() {
    let folder = Folder::new();
    let _core = Core::start(&folder).await;
    panic!("on purpose");
}
