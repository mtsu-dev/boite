//! The machine as a whole: what it is, and how much of it is taken.

use crate::os::machine::limit;
pub use crate::os::machine::{disks, label, memory, policy, processor, release, times};
#[cfg(target_os = "linux")]
pub use crate::os::work::{cards, held, moved};
use std::time::Duration;

/// A graphics card, with what its driver says of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    pub percent: Option<f64>,
    /// Bytes of its own memory.
    pub used: Option<u64>,
    pub total: Option<u64>,
}

/// What one thread of a process read from the disks and wrote to them, in bytes since it started. Its number and its
/// start know it from any other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub id: (u32, u64),
    pub read: u64,
    pub written: u64,
}

/// A group of processes with a limit that slows them down before they fail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub group: String,
    /// In bytes, that limit and what it holds now.
    pub most: u64,
    pub used: u64,
    /// How often it came to its limit, and how long one of its processes waited for memory.
    pub times: u64,
    pub waited: Duration,
}

#[cfg(not(target_os = "linux"))]
pub fn moved(_processes: &[u32]) -> Vec<Moved> {
    vec![]
}

#[cfg(not(target_os = "linux"))]
pub fn held(_pid: u32) -> Option<Held> {
    None
}

/// The graphics cards, or `None` where nothing here tells of them.
#[cfg(not(target_os = "linux"))]
pub async fn cards() -> Option<Vec<Card>> {
    None
}

/// How long the processors did nothing, and how long that could have been. Two readings make a percentage.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    pub idle: u64,
    pub total: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Memory {
    pub total: u64,
    /// What a new process could have.
    pub available: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Disk {
    pub name: String,
    pub total: u64,
    pub free: u64,
}

/// How much memory the programs of this machine may use together: all of it, or what a container was given.
pub fn usable_memory() -> Option<u64> {
    let whole = memory()?.total;
    Some(limit().map_or(whole, |limit| limit.min(whole)))
}
