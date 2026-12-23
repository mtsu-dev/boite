//! The windows of a Mac, which it shows only through ScreenCaptureKit, once a person allowed Boite to record the screen.

use crate::windows::{Picture, Trouble, Window};

const WHY: &str = "window capture on macOS needs ScreenCaptureKit, which Boite does not drive yet";

pub fn list() -> Result<Vec<Window>, Trouble> {
    Err(Trouble::Unavailable(WHY.into()))
}

/// There is none.
pub enum View {}

impl View {
    pub fn open(_: u64) -> Result<Self, Trouble> {
        Err(Trouble::Unavailable(WHY.into()))
    }

    pub fn picture(&mut self) -> Result<Picture, Trouble> {
        match *self {}
    }
}
