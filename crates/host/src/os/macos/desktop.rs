//! There is no desktop here yet.

use crate::desktop::Way;
use anyhow::{Result, bail};

pub fn way() -> Result<Way, String> {
    Err("programs of an agent on macOS open among the windows of the person, which Boite does not do yet".into())
}

pub fn hold(_name: &str) -> Result<()> {
    bail!("only Windows has hidden desktops")
}

pub fn run(_name: &str, _program: &str, _args: &[&str]) -> Result<i32> {
    bail!("only Windows has hidden desktops")
}
