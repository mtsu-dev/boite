//! A desktop for programs whose windows nobody is to see: what this system has for it.

pub use crate::os::{
    desktop::{app, clear, way},
    mouse::Mouse,
    programs,
};
use anyhow::Result;
use std::collections::HashSet;

/// How a desktop is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// By a display of its own, which every program is told of.
    Display,
    /// It is a hidden one of the person's session. One process [holds](hold) it and others [run](run) programs there.
    Hidden,
    /// It is that of the person, and the [apps](app) [open](run) behind what they do.
    Behind,
}

/// A part of a screen, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// What a mouse does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    pub to: (i32, i32),
    /// Whether the left button is down there, and the right one.
    pub down: [bool; 2],
    /// How far the wheel turns, upwards if positive.
    pub notches: i32,
}

/// The numbers of these programs and of all that they started, among [all](programs).
pub fn below(mut these: Vec<u32>, all: &[(u32, u32, String)]) -> HashSet<u32> {
    let mut found = HashSet::new();
    while let Some(parent) = these.pop() {
        if found.insert(parent) {
            these.extend(all.iter().filter(|(_, its, _)| *its == parent).map(|(pid, ..)| *pid));
        }
    }
    found
}

/// Makes a hidden desktop, says how large it is, and keeps it until the input of this process ends.
pub fn hold(name: &str) -> Result<()> {
    crate::os::desktop::hold(name)
}

/// Runs a program on a desktop in place of this process, and gives the code it ended with. That of an [app] comes to
/// be another process, whose number is the first line this one says.
pub fn run(name: &str, program: &str, args: &[&str]) -> Result<i32> {
    crate::os::desktop::run(name, program, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_program_started_is_below_it() {
        let all = [(1, 0), (2, 1), (3, 2), (4, 9)].map(|(pid, parent)| (pid, parent, String::new()));
        assert_eq!(below(vec![2, 4], &all), HashSet::from([2, 3, 4]));
    }
}
