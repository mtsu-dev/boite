//! No walls: this system has none that are kept up for others to use.

use crate::sandbox::Room;
use anyhow::{Result, bail};
use std::path::Path;
use tokio::process::Command;

pub enum Walls {}

impl Walls {
    pub fn are_there() -> bool {
        false
    }

    pub async fn raise(_room: &Room) -> Result<Self> {
        bail!("execution.platform: no native protected execution boundary on this host")
    }

    pub fn command(&self, _: &Room, _: &str, _: &[String], _: &Path, _: &Path) -> Result<Command> {
        match *self {}
    }

    pub fn fall(&self) -> Result<()> {
        match *self {}
    }
}
