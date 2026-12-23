//! The machine as a whole: what it is, and how much of it is taken.

use crate::os::machine::limit;
pub use crate::os::machine::{disks, gpus, label, memory, policy, processor, times};
use std::collections::HashMap;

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

/// A graphics card, as far as its driver says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// How busy the busiest of its parts is.
    pub percent: Option<f64>,
    pub used: Option<u64>,
    pub total: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Gpus {
    pub cards: Vec<Gpu>,
    /// How much of the busiest part of one each process that was asked about takes, where the system says.
    pub shares: Option<HashMap<u32, f64>>,
}

/// How much memory the programs of this machine may use together: all of it, or what a container was given.
pub fn usable_memory() -> Option<u64> {
    let whole = memory()?.total;
    Some(limit().map_or(whole, |limit| limit.min(whole)))
}
