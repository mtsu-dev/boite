//! Where the window keeps what is its own. `browser/disk.rs` has the same for a page.

pub use std::fs::{create_dir_all, read, remove_dir_all, remove_file, rename, write};
use std::{
    fs::OpenOptions,
    io::{Result, Write},
    path::Path,
};

/// Writes a new file that nobody but this user reads.
pub fn write_own(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new();
    file.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    file.open(path)?.write_all(bytes)
}
