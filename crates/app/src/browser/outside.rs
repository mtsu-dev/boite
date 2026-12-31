//! What a page hands to its browser. It has no file and no folder of the computer it is on.

#[cfg(target_os = "android")]
use crate::browser::java::Views;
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

/// Whether the system has a way to give things to another app, which it lets the person choose.
pub const SENDS: bool = cfg!(target_os = "android");

/// Has it give this file, among the downloads by now, and a text.
#[cfg(target_os = "android")]
pub use crate::browser::java::{says, sends};

#[cfg(target_arch = "wasm32")]
pub const fn sends(_: &Path) {}

#[cfg(target_arch = "wasm32")]
pub const fn says(_: &str) {}

/// Whether the system still has what was saved, at no place of the disk that the window can look at.
#[cfg(target_os = "android")]
pub use crate::browser::java::{keeps, told};

#[cfg(target_arch = "wasm32")]
pub const fn keeps(_: &Path) -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
pub fn told(file: &Path) -> String {
    file.display().to_string()
}

#[cfg_attr(target_arch = "wasm32", expect(unused_variables, reason = "a browser has it, and says so itself"))]
pub fn open(_: &Link, _: &'static Words, path: PathBuf) {
    #[cfg(target_os = "android")]
    crate::browser::java::views(&path, Views::File);
}

pub fn launch(_: &Link, _: &'static Words, _: PathBuf) {}

#[cfg_attr(target_arch = "wasm32", expect(unused_variables, reason = "a browser has it, and says so itself"))]
pub fn show(_: &Link, _: &'static Words, path: PathBuf) {
    #[cfg(target_os = "android")]
    crate::browser::java::views(&path, Views::Downloads);
}

/// Has the system open an address of another kind than a page, of those that have a program for it on a phone too. The
/// one of a script would do as it likes with this page.
pub fn address(_: &Link, _: &'static Words, address: String) {
    let known = ["mailto:", "steam:"].iter().any(|kind| address.starts_with(kind));
    if known {
        crate::browser::follow(&address);
    }
}

pub fn ending(path: &Path) -> String {
    path.extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default()
}
