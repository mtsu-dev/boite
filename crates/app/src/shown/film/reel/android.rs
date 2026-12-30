//! Android reads films with what is yet to be asked of it.

use super::{Head, Reel};
use std::path::Path;

pub fn open(_: &Path, _: u32) -> Result<(Head, Box<dyn Reel>), String> {
    Err("no film is read on a phone yet".into())
}
