//! What reads the pictures of a film, with what each system has for it.

use std::path::Path;
#[cfg(not(windows))]
use std::time::Duration;

/// A film that gives nothing for this long gives nothing at all. A computer that is busy elsewhere takes over 5 seconds.
#[cfg(not(windows))]
const PATIENCE: Duration = Duration::from_secs(20);
#[cfg(any(not(windows), test))]
const SLOW: &str = "This film gave no picture for 20 seconds.";

/// A film as it says itself, once it is opened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    /// As it is seen: turned, and with square points.
    pub size: [u32; 2],
    pub seconds: f64,
}

/// One picture of it.
pub struct Frame {
    /// The second it is shown at.
    pub at: f64,
    pub size: [usize; 2],
    /// Red, green, blue, opaque: four bytes a point, no padding.
    pub rgba: Vec<u8>,
}

/// Reads one film, on a thread of its own: it is opened, read and dropped there.
pub trait Reel {
    /// The next picture, or nothing at the end.
    fn next(&mut self) -> Result<Option<Frame>, String>;
    /// Goes to this second: the next picture is the one that is seen then.
    fn to(&mut self, second: f64) -> Result<(), String>;
}

/// Opens a film. `most` is the longest side that is drawn: a larger one may come smaller, where the system can.
pub fn open(path: &Path, most: u32) -> Result<(Head, Box<dyn Reel>), String> {
    system::open(path, most)
}

#[cfg(any(target_os = "macos", test))]
#[path = "reel/apart.rs"]
mod apart;
#[cfg_attr(windows, path = "reel/windows.rs")]
#[cfg_attr(target_os = "macos", path = "reel/mac.rs")]
#[cfg_attr(target_os = "linux", path = "reel/linux.rs")]
mod system;
