//! Keeps the agents behind what a person does on the same machine.

use super::system::Behind;
use crate::frame::{Bounds, News};
use std::{io, process::Command};

/// These systems hold a program to nothing else that another asks for. What takes too much memory is ended by the core.
pub struct Keeper(Behind);

impl Keeper {
    pub fn new(_tell: impl Fn(News)) -> io::Result<Self> {
        Ok(Self(Behind::new()))
    }

    pub fn hold(&self, _bounds: Bounds) {}

    pub fn end(&self) {}

    pub(super) fn take(&self, command: &mut Command) {
        self.0.put(command);
    }
}
