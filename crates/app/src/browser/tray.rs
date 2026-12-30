//! A page has no place beside the clock.

use super::Wish;
use crate::words::Words;

pub enum Tray {}

pub const fn is_there() -> bool {
    false
}

impl Tray {
    pub fn make(_: &'static Words, _: impl Fn(Wish) + Clone + Send + Sync + 'static) -> Option<Self> {
        None
    }

    pub fn speak(&mut self, _: &'static Words) {
        match *self {}
    }
}
