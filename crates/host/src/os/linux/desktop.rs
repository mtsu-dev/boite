//! A display that draws in memory is a program like another here.

use crate::desktop::Way;
use anyhow::{Result, bail};

pub fn way() -> Result<Way, String> {
    Ok(Way::Display)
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
