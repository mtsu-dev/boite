//! Folders that are copied in one call, whatever is in them: only Linux has them, on btrfs.

use std::{
    io::{Error, ErrorKind, Result},
    path::Path,
    time::SystemTime,
};

fn none<T>() -> Result<T> {
    Err(Error::from(ErrorKind::Unsupported))
}

pub fn make(_path: &Path) -> Result<()> {
    none()
}

pub fn copy(_from: &Path, _to: &Path) -> Result<()> {
    none()
}

pub fn flush(_path: &Path) -> Result<()> {
    none()
}

pub fn freeze(_path: &Path, _is_frozen: bool) -> Result<()> {
    none()
}

pub fn id(_path: &Path) -> Result<String> {
    none()
}

pub fn remove(_path: &Path, _id: &str) -> Result<()> {
    none()
}

pub fn exchange(_one: &Path, _other: &Path) -> Result<()> {
    none()
}

pub fn known(_file: &Path) -> Result<[u32; 5]> {
    none()
}

pub fn date(_file: &Path, _at: SystemTime) -> Result<()> {
    none()
}
