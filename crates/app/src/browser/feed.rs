//! The server that served a page brings its next one: a page reads no release from the internet.

use super::{Source, Why};
use serde::de::DeserializeOwned;
use std::io::{self, Read};

pub struct Web;

pub struct Rest {
    pub body: Box<dyn Read>,
    pub at: u64,
    pub total: Option<u64>,
    pub name: Option<String>,
}

impl Web {
    pub const fn new(_: &Source) -> Self {
        Self
    }

    pub fn describes<T: DeserializeOwned>(&self, _: &str) -> Result<T, Why> {
        Err(Why::Cut)
    }

    pub fn package(&self, _: &str, _: u64, _: Option<&str>) -> Result<Rest, Why> {
        Err(Why::Cut)
    }
}

pub fn stopped(_: &io::Error) -> Why {
    Why::Cut
}
