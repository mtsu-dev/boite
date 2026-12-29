//! What a prompt may carry, in the words of `packages/contracts/src/attachment-validation.ts`.

use super::is_named;
use crate::error::{Result, refuse};
use api::{
    attachments::{IMAGES, LARGEST, LARGEST_TURN, MOST},
    messages::{Attachment, Kind},
};

pub fn check(files: &[Attachment]) -> Result<()> {
    if files.len() > MOST {
        refuse!("a turn carries at most {MOST} attachments, this one has {}", files.len());
    }
    let total = check_each(files)?;
    if total > LARGEST_TURN {
        let most = LARGEST_TURN >> 20;
        refuse!("the attachments weigh {} MB together, over the {most} MB one turn may carry", megabytes(total));
    }
    Ok(())
}

/// The same for files that do not go yet, be there too many of them. Gives what they weigh together.
pub fn check_each(files: &[Attachment]) -> Result<u64> {
    let mut total = 0;
    for (index, file) in files.iter().enumerate() {
        if file.name.as_ref().is_some_and(|name| name.encode_utf16().count() > 255) {
            refuse!("attachment {}: name must be null or a string of at most 255 characters", index + 1);
        }
        let (label, mime_type) = (label(file, index), &file.mime_type);
        if !is_media_type(mime_type) {
            refuse!("{label}: mimeType must be a media type such as application/pdf");
        }
        if file.kind == Kind::Image && !IMAGES.contains(&&**mime_type) {
            refuse!("{label}: {mime_type} is not an image format an agent reads ({})", IMAGES.join(", "));
        }
        let whole = || decoded(&file.data).filter(|bytes| *bytes > 0 || file.kind == Kind::File);
        let Some(bytes) = (if is_named(&file.data) { Some(weight(file)) } else { whole() }) else {
            refuse!("{label}: the attachment data is not base64 (no data: prefix, no line breaks)");
        };
        if bytes > LARGEST {
            refuse!("{label}: {} MB is over the {} MB a file may weigh", megabytes(bytes), LARGEST >> 20);
        }
        total += bytes;
    }
    Ok(total)
}

/// How much of a turn a file takes that the core keeps. An agent opens a file where it is, however large, and is given an
/// image whole.
pub fn weight(file: &Attachment) -> u64 {
    let bytes = || file.data.rsplit(':').next().and_then(|bytes| bytes.parse().ok());
    if file.kind == Kind::Image { bytes().unwrap_or_default() } else { 0 }
}

/// What a person calls it.
pub fn label(file: &Attachment, index: usize) -> String {
    file.name.clone().unwrap_or_else(|| format!("attachment {}", index + 1))
}

pub fn is_media_type(text: &str) -> bool {
    let word = |word: &str| {
        !word.is_empty() && word.chars().all(|letter| letter.is_ascii_alphanumeric() || "_.+-".contains(letter))
    };
    text.len() <= 128 && text.split_once('/').is_some_and(|(kind, name)| word(kind) && word(name))
}

/// How many bytes a base64 text stands for, or `None` when it is something else.
fn decoded(text: &str) -> Option<u64> {
    let letters = text.trim_end_matches('=');
    let padding = text.len() - letters.len();
    let right = text.len().is_multiple_of(4)
        && padding <= 2
        && letters.bytes().all(|letter| letter.is_ascii_alphanumeric() || letter == b'+' || letter == b'/');
    right.then(|| text.len() as u64 / 4 * 3 - padding as u64)
}

fn megabytes(bytes: u64) -> String {
    // The half goes up, which the format does not do by itself.
    format!("{:.1}", (bytes as f64 / f64::from(1 << 20) * 10.0).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    #[test]
    fn a_prompt_is_refused_for_the_first_thing_that_is_wrong() {
        let file = |kind, mime_type: &str, data: &str| Attachment {
            kind,
            mime_type: mime_type.into(),
            data: data.into(),
            name: Some("a".into()),
        };
        let heavy = "AAAA".repeat((4 << 20) / 3);
        let cases = [
            (vec![file(Kind::File, "text/plain", "")], None),
            (vec![file(Kind::Image, "image/png", "AAA=")], None),
            (vec![file(Kind::File, "a/b", "upload:x:99999999")], None),
            (
                vec![file(Kind::Image, "image/png", "upload:x:6291456")],
                Some("a: 6.0 MB is over the 5 MB a file may weigh"),
            ),
            (vec![file(Kind::File, "text", "")], Some("a: mimeType must be a media type")),
            (vec![file(Kind::Image, "image/bmp", "AAAA")], Some("a: image/bmp is not an image format an agent reads")),
            (vec![file(Kind::Image, "image/png", "")], Some("a: the attachment data is not base64")),
            (vec![file(Kind::File, "a/b", "data:x")], Some("a: the attachment data is not base64")),
            (vec![file(Kind::File, "a/b", &heavy.repeat(2))], Some("a: 8.0 MB is over the 5 MB a file may weigh")),
            (vec![file(Kind::File, "a/b", &heavy); 3], Some("the attachments weigh 12.0 MB together, over the 10 MB")),
            (vec![file(Kind::File, "a/b", ""); 51], Some("a turn carries at most 50 attachments, this one has 51")),
        ];
        for (files, wanted) in cases {
            match (check(&files), wanted) {
                (Ok(()), None) => {}
                (Err(Error::Refused(said)), Some(wanted)) => assert!(said.starts_with(wanted), "{said}"),
                (made, wanted) => panic!("{made:?} where {wanted:?} was due"),
            }
        }
        // One of them alone may still go: the person has yet to take the others out.
        let three = vec![file(Kind::File, "a/b", &heavy); 3];
        assert_eq!(check_each(&three).unwrap(), 3 * check_each(&three[..1]).unwrap());
    }
}
