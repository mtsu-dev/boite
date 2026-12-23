//! The windows that programs show on this machine, and pictures of them. Nothing here moves, raises or draws in one.

pub use crate::os::view::{View, list};

#[derive(Clone, Debug)]
pub struct Window {
    /// What the system calls it, until it closes. Another window can have the same later.
    pub id: u64,
    /// 0 when it is not known.
    pub pid: u32,
    /// The program behind it, empty when the system does not tell.
    pub path: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub is_minimized: bool,
}

/// What a window shows: rows from the top, three bytes a pixel, red first.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Why there is no window, or no picture of it.
#[derive(Debug, PartialEq, Eq)]
pub enum Trouble {
    /// This machine shows its windows to nobody, or has none.
    Unavailable(String),
    Gone,
    Minimized,
    Failed(String),
}
