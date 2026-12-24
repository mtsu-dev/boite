//! Codex Computer Use is not made for Linux.

use crate::computer::Found;
use std::path::PathBuf;

pub async fn find() -> Result<Found, String> {
    Err("Codex Computer Use runs on Windows and macOS only".into())
}

pub fn watched() -> Vec<PathBuf> {
    vec![]
}
