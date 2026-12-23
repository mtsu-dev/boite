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
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A window has something in it once one of these many pixels of it is not black.
const LOOKED_AT: usize = 65_536;

impl Picture {
    /// What a window that the machine draws past us looks like: a game that has the whole screen, a protected film.
    pub fn is_black(&self) -> bool {
        let pixels = self.pixels.as_chunks::<3>().0;
        let step = (pixels.len() / LOOKED_AT).max(1);
        pixels.iter().step_by(step).all(|pixel| pixel.iter().all(|part| *part <= 8))
    }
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

#[cfg(test)]
mod tests {
    use super::Picture;

    #[test]
    fn a_black_window_is_told_from_a_dark_one() {
        let mut picture = Picture { width: 300, height: 200, pixels: vec![6; 300 * 200 * 3] };
        assert!(picture.is_black());
        picture.pixels[90_000] = 40;
        assert!(!picture.is_black());
    }
}
