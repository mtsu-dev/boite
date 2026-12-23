//! What a change comes to, where the system tells of a folder with all that is in it.

use super::Enters;
use std::{fs, path::Path};

/// Adds the files that something at this path means. A new folder came with all that is in it. Another is written
/// whenever something in it is, which says nothing.
pub fn add(root: &Path, path: String, is_new: bool, is_gone: bool, enters: &Enters, found: &mut Vec<String>) {
    match fs::symlink_metadata(root.join(&path)).is_ok_and(|kind| kind.is_dir()) {
        true if is_new => walk(root, path, enters, found),
        true if !is_gone => {}
        _ => found.push(path),
    }
}

fn walk(root: &Path, first: String, enters: &Enters, found: &mut Vec<String>) {
    let mut next = vec![first];
    while let Some(folder) = next.pop() {
        for entry in fs::read_dir(root.join(&folder)).into_iter().flatten().flatten().filter(|_| enters(&folder)) {
            let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_folder { &mut next } else { &mut *found }.push(path);
        }
    }
}
