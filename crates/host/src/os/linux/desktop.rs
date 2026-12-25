//! A display that draws in memory is a program like another here.

use super::{has, processes};
use crate::desktop::Way;
use anyhow::{Result, bail};
use rustix::process::{Signal, kill_process};

pub fn way() -> Result<Way, String> {
    if cfg!(target_os = "android") {
        return Err("Boite has no desktop for android".into());
    }
    Ok(Way::Display)
}

/// Ends what still has this variable of a desktop that is over: whoever started it there may be gone, and then nothing
/// else says where it belongs.
pub fn clear(mark: &str) {
    for left in processes().into_iter().filter(|process| has(process.pid, mark)) {
        // One that ended meanwhile needs nothing more.
        let _ = kill_process(left.pid, Signal::KILL);
    }
}

/// Only a Mac has programs that are folders.
pub fn app(_name: &str) -> Option<String> {
    None
}

pub fn hold(_name: &str) -> Result<()> {
    bail!("only Windows has hidden desktops")
}

pub fn run(_name: &str, _program: &str, _args: &[&str]) -> Result<i32> {
    bail!("only Windows has hidden desktops")
}
