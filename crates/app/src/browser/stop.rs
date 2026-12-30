//! A page ends no core.

use super::Why;
use std::{fs::File, path::Path};

#[derive(Default)]
pub struct Gate;

impl Gate {
    pub const fn close(&self) {}

    pub const fn open(&self) {}

    pub const fn cancel(&self) {}
}

pub const fn stop(_: &Path, _: &Gate, _: bool, _: &dyn Fn()) -> Result<Option<File>, Option<Why>> {
    Err(None)
}
