//! The two sides of a comparison: a file as it is and as it was, each cut to what a page shows.

use api::git::{GitChangeStatus, GitDiff};
use std::{
    borrow::Cow,
    io::{self, ErrorKind, Read},
    path::Path,
};

/// What is too large to be compared at all.
pub const COMPARED: u64 = 16 << 20;
/// How much of one side is shown.
const SHOWN: usize = 1 << 20;
/// Where a text would have no zero byte.
pub(super) const PROBE: usize = 8000;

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
    let binary = [&old, &new].into_iter().flatten().any(|bytes| Letters::of(bytes).is_none());
    let differ = matches!((&old, &new), (Some(old), Some(new)) if old != new);
    let mut truncated = false;
    let [old_text, new_text] = [old, new].map(|bytes| {
        let mut bytes = bytes.filter(|_| !binary)?;
        let letters = Letters::of(&bytes)?;
        if bytes.len() > SHOWN {
            truncated = true;
            letters.cut(&mut bytes, SHOWN);
        }
        Some(letters.read(&bytes).0)
    });
    // The same letters written in another way: no line of it is another.
    if differ && !truncated && old_text == new_text {
        return GitDiff {
            path,
            old_path,
            status,
            old_text: None,
            new_text: None,
            binary: true,
            truncated,
            executable: None,
        };
    }
    GitDiff { path, old_path, status, old_text, new_text, binary, truncated, executable: None }
}

/// How a file writes its letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Letters {
    Utf8,
    /// Two bytes each or more, as programs of Windows write them: the big half first or last, with a mark before them
    /// or without.
    Utf16 {
        is_big: bool,
        is_marked: bool,
    },
}

impl Letters {
    /// Nothing for a file that is no text.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        let start = &bytes[..bytes.len().min(PROBE)];
        let marked = [[0xff, 0xfe], [0xfe, 0xff]].iter().position(|mark| start.starts_with(mark));
        let found = match marked {
            Some(at) => &[Self::Utf16 { is_big: at == 1, is_marked: true }][..],
            None if !start.contains(&0) => return Some(Self::Utf8),
            None => &[false, true].map(|is_big| Self::Utf16 { is_big, is_marked: false }),
        };
        // A text that is not UTF-8 may begin like a mark.
        let plain = || (!start.contains(&0)).then_some(Self::Utf8);
        found.iter().copied().find(|letters| letters.fits(start)).or_else(plain)
    }

    /// Whether what a file begins with makes sense like this: letters and the ends of lines, and without a mark mostly
    /// those of Europe, for two bytes of any picture are a letter of somewhere.
    fn fits(self, start: &[u8]) -> bool {
        let Self::Utf16 { is_big, is_marked } = self else { return true };
        let units = units(start, is_big);
        // The last letter may be cut in two.
        let whole = &units[..units.len() - usize::from(units.last().is_some_and(opens))];
        let is_letter = |letter: char| !letter.is_control() || ['\t', '\n', '\r', '\x0c', '\x1b'].contains(&letter);
        let near = whole.iter().filter(|unit| **unit < 0x100).count();
        char::decode_utf16(whole.iter().copied()).all(|letter| letter.is_ok_and(is_letter))
            && (is_marked || near * 2 > whole.len())
    }

    /// Shortens a text to `most` bytes, never in the middle of a letter.
    pub fn cut(self, text: &mut Vec<u8>, most: usize) {
        text.truncate(most);
        match self {
            Self::Utf8 => {
                if let Err(error) = str::from_utf8(text)
                    && error.error_len().is_none()
                {
                    text.truncate(error.valid_up_to());
                }
            }
            Self::Utf16 { is_big, .. } => {
                text.truncate(text.len() & !1);
                if units(text, is_big).last().is_some_and(opens) {
                    text.truncate(text.len() - 2);
                }
            }
        }
    }

    /// The text, and whether something in it is no letter.
    pub fn read(self, bytes: &[u8]) -> (String, bool) {
        match self {
            Self::Utf8 => {
                let text = String::from_utf8_lossy(bytes);
                let is_lossy = matches!(text, Cow::Owned(_));
                (text.into(), is_lossy)
            }
            Self::Utf16 { is_big, is_marked } => {
                let units = units(bytes, is_big);
                let units = &units[usize::from(is_marked)..];
                let text = String::from_utf16(units);
                let is_lossy = text.is_err() || bytes.len() % 2 == 1;
                (text.unwrap_or_else(|_| String::from_utf16_lossy(units)), is_lossy)
            }
        }
    }

    /// A text as this file writes it.
    pub fn write(self, text: &str) -> Vec<u8> {
        let Self::Utf16 { is_big, is_marked } = self else { return text.into() };
        let mark = is_marked.then_some(0xfeff);
        let units = mark.into_iter().chain(text.trim_start_matches('\u{feff}').encode_utf16());
        units.flat_map(|unit| if is_big { unit.to_be_bytes() } else { unit.to_le_bytes() }).collect()
    }
}

fn units(bytes: &[u8], is_big: bool) -> Vec<u16> {
    let (pairs, _) = bytes.as_chunks();
    pairs.iter().map(|pair| if is_big { u16::from_be_bytes(*pair) } else { u16::from_le_bytes(*pair) }).collect()
}

/// Whether it is the first half of a letter.
fn opens(unit: &u16) -> bool {
    (0xd800..0xdc00).contains(unit)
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
            Letters::Utf8.cut(&mut bytes, most);
            assert_eq!(str::from_utf8(&bytes).unwrap(), kept, "{text} at {most}");
        }
    }

    #[test]
    fn a_text_of_windows_is_read_and_written_as_it_is() {
        for (is_big, is_marked) in [(false, false), (false, true), (true, false), (true, true)] {
            let letters = Letters::Utf16 { is_big, is_marked };
            let bytes = letters.write("caf\u{e9} 😀\r\n");
            assert_eq!(Letters::of(&bytes), Some(letters));
            assert_eq!(letters.read(&bytes), ("caf\u{e9} 😀\r\n".into(), false));
            let mut cut = letters.write("a😀");
            let most = cut.len() - 1;
            letters.cut(&mut cut, most);
            assert_eq!(letters.read(&cut), ("a".into(), false), "no half of a letter");
        }
        for binary in
            [&b"\x7fELF\x02\x01\x01\0\0\0\0\0"[..], b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", b"\xff\xfe\0\0a\0\0\0", b"\0"]
        {
            assert_eq!(Letters::of(binary), None, "{binary:?}");
        }
        assert_eq!(Letters::of(b"\xff\xfe\x01\xdcab"), Some(Letters::Utf8), "no zero in it");
    }
}
