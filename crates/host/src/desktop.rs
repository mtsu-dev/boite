//! A desktop for programs whose windows nobody is to see: what this system has for it.

pub use crate::os::{desktop::way, programs};
use anyhow::Result;

/// How a desktop is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// By a display of its own, which every program is told of.
    Display,
    /// It is a hidden one of the person's session. One process [holds](hold) it and others [run](run) programs there.
    Hidden,
}

/// Makes a hidden desktop, says how large it is, and keeps it until the input of this process ends.
pub fn hold(name: &str) -> Result<()> {
    crate::os::desktop::hold(name)
}

/// Runs a program on a hidden desktop in place of this process, and gives the code it ended with.
pub fn run(name: &str, program: &str, args: &[&str]) -> Result<i32> {
    crate::os::desktop::run(name, program, args)
}
