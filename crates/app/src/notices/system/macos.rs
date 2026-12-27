//! The notifications of macOS, through its own script runner: a program that is no signed bundle has no other way. A
//! press on one opens nothing, since the system does not say it.

use super::Shows;
use crate::notices::{Errand, Hears};
use std::process::Command;

const SCRIPT: [&str; 3] =
    ["on run argv", "display notification (item 2 of argv) with title (item 1 of argv)", "end run"];

pub struct Service;

impl Service {
    #[expect(clippy::unnecessary_wraps, reason = "another system can have no service")]
    pub fn reach(_: &Hears) -> Option<Self> {
        Some(Self)
    }
}

impl Shows for Service {
    fn run(&mut self, errand: &Errand) -> Option<()> {
        let Errand::Show(notice) = errand else { return Some(()) };
        let lines = SCRIPT.iter().flat_map(|line| ["-e", line]);
        // Its words are arguments, never a script.
        let shows = Command::new("osascript").args(lines).args(["--", &notice.title, &notice.body]).status().ok()?;
        shows.success().then_some(())
    }
}
