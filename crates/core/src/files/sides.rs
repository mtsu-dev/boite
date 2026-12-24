//! The two sides of a comparison: a file as it is and as it was, each cut to what a page shows.

use api::git::{GitChangeStatus, GitDiff};
use std::{
    io::{self, ErrorKind, Read},
    path::Path,
};

/// What is too large to be compared at all.
pub const COMPARED: u64 = 16 << 20;
/// How much of one side is shown.
const SHOWN: usize = 1 << 20;
/// Where a text would have no zero byte.
const PROBE: usize = 8000;

/// One side of a comparison.
pub enum Side {
    None,
    Large,
    Some(Vec<u8>),
}

/// A file as it is on disk. Of a link, where it leads: following it could show a file from elsewhere.
pub fn side(path: &Path) -> io::Result<Side> {
    let read = || -> io::Result<Side> {
        let metadata = path.symlink_metadata()?;
        if metadata.is_symlink() {
            return Ok(Side::Some(path.read_link()?.to_string_lossy().as_bytes().to_vec()));
        }
        if !metadata.is_file() {
            return Ok(Side::None);
        }
        let mut file = host::open_file(path, false)?;
        Ok(match file.metadata()?.len() {
            0..=COMPARED => {
                let mut bytes = vec![];
                // One more than is shown, for the page to say that there is more.
                file.by_ref().take(SHOWN as u64 + 1).read_to_end(&mut bytes)?;
                Side::Some(bytes)
            }
            _ => Side::Large,
        })
    };
    match read() {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(Side::None),
        read => read,
    }
}

pub fn compare(path: String, old_path: Option<String>, status: GitChangeStatus, old: Side, new: Side) -> GitDiff {
    let [old, new] = [old, new].map(|side| if let Side::Some(bytes) = side { Some(bytes) } else { None });
    let binary = [&old, &new].into_iter().flatten().any(|bytes| is_binary(bytes));
    let mut truncated = false;
    let [old_text, new_text] = [old, new].map(|bytes| {
        let mut bytes = bytes.filter(|_| !binary)?;
        if bytes.len() > SHOWN {
            truncated = true;
            cut(&mut bytes, SHOWN);
        }
        Some(String::from_utf8_lossy(&bytes).into())
    });
    GitDiff { path, old_path, status, old_text, new_text, binary, truncated }
}

pub(super) fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(PROBE)].contains(&0)
}

/// Shortens a text to `most` bytes, never in the middle of a letter.
pub(super) fn cut(text: &mut Vec<u8>, most: usize) {
    text.truncate(most);
    if let Err(error) = str::from_utf8(text)
        && error.error_len().is_none()
    {
        text.truncate(error.valid_up_to());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_text_ends_with_a_whole_letter() {
        for (text, most, kept) in
            [("abc", 9, "abc"), ("abc", 2, "ab"), ("aé", 2, "a"), ("aéb", 3, "aé"), ("a😀", 4, "a")]
        {
            let mut bytes = text.as_bytes().to_vec();
            cut(&mut bytes, most);
            assert_eq!(str::from_utf8(&bytes).unwrap(), kept, "{text} at {most}");
        }
    }
}
