//! Only on Linux does a conversation have a mouse of its own: here there is that of the person, which nobody else moves.

use crate::{
    desktop::{Area, Motion},
    windows::Picture,
};
use anyhow::{Result, bail};

pub enum Mouse {}

impl Mouse {
    pub fn take(_display: &str, _cookie: Vec<u8>) -> Result<Self> {
        bail!("only Linux has a display with a mouse of its own")
    }

    pub fn size(&self) -> (u32, u32) {
        match *self {}
    }

    pub fn at(&self) -> Result<(i32, i32)> {
        match *self {}
    }

    pub fn go(&mut self, _motion: Motion) -> Result<()> {
        match *self {}
    }

    pub fn sees(&self, _area: Area) -> Result<Picture> {
        match *self {}
    }
}
