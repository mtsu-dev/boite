//! What a page hands to its browser. It has no file and no folder of the computer it is on.

use crate::{link::Link, words::Words};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Missing,
    Read,
    Runs,
}

pub const fn kind(_: &Path, _: bool) -> Kind {
    Kind::Missing
}

pub fn open(_: &Link, _: &'static Words, _: PathBuf) {}

pub fn launch(_: &Link, _: &'static Words, _: PathBuf) {}

pub fn show(_: &Link, _: &'static Words, _: PathBuf) {}

/// Has the system open an address of another kind than a page, of those that have a program for it on a phone too. The
/// one of a script would do as it likes with this page.
pub fn address(_: &Link, _: &'static Words, address: String) {
    let known = ["mailto:", "steam:"].iter().any(|kind| address.starts_with(kind));
    if known && let Some(window) = web_sys::window() {
        let _ = window.open_with_url_and_target(&address, "_self");
    }
}

pub fn ending(path: &Path) -> String {
    path.extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default()
}
