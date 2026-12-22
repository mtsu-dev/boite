//! A display that draws in memory is a program like another here.

use crate::desktop::Way;
use anyhow::{Result, bail};

#[expect(clippy::unnecessary_wraps, reason = "other systems have none")]
pub fn way() -> Result<Way, String> {
    Ok(Way::Display)
}

pub fn hold(_name: &str) -> Result<()> {
    bail!("only Windows has hidden desktops")
}

pub fn run(_name: &str, _program: &str, _args: &[&str]) -> Result<i32> {
    bail!("only Windows has hidden desktops")
}
