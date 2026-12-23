//! Files that are on the disk with other line endings than git has them with.
//!
//! Git can be told to end the lines of a file its own way as it writes it, which git for Windows does, and takes that
//! back as it reads one. Most agents end theirs with `\n` everywhere, and such a file has to come back as it was. Once
//! it changed, only the size that an index noted still says which of the two was there.

use crate::{
    error::Result,
    git::{Git, records},
};
use std::collections::BTreeSet;

/// More than this in names does not fit in what a program can be given on Windows. Then all files are listed.
const NAMED: usize = 16 << 10;

/// Which of some files, listed with `-z`, had another size than what git has of them when the index last saw them. One
/// that is in no index is not among them.
pub(super) async fn endings(git: &Git, files: &[u8]) -> Result<BTreeSet<String>> {
    if files.is_empty() {
        return Ok(BTreeSet::new());
    }
    let named = records(files).map(host::path_of).filter(|_| files.len() <= NAMED);
    let list = ["ls-files", "--stage", "--debug", "-z", "--"].map(Into::into);
    let listed = git.run(list.into_iter().chain(named)).await?;
    let wanted: BTreeSet<_> = records(files).collect();
    let mut known = parse(&listed);
    known.retain(|(_, name, _)| wanted.contains(name));
    let ids: String = known.iter().map(|(id, ..)| format!("{id}\n")).collect();
    let sizes = git.feed(["cat-file", "--batch-check=%(objectsize)"], ids.as_bytes()).await?;
    let sizes = String::from_utf8_lossy(&sizes);
    let other = known.iter().zip(sizes.lines()).filter(|((.., size), own)| size.as_deref() != Some(*own));
    Ok(other.map(|((_, name, _), _)| String::from_utf8_lossy(name).into_owned()).collect())
}

/// The id, the name and the size on the disk of each file. Git may say the last another way one day.
fn parse(listed: &[u8]) -> Vec<(String, &[u8], Option<String>)> {
    let mut found: Vec<(String, &[u8], Option<String>)> = vec![];
    for piece in listed.split(|byte| *byte == 0) {
        // Five lines about a file come after its name, right before the next file.
        let is_first = found.is_empty();
        let mut lines = piece.splitn(if is_first { 1 } else { 6 }, |byte| *byte == b'\n');
        if let Some((.., size)) = found.last_mut() {
            let line = String::from_utf8_lossy(lines.nth(4).unwrap_or_default());
            *size = line.trim().strip_prefix("size: ").and_then(|rest| rest.split('\t').next()).map(Into::into);
        }
        // `mode id stage`, a tab, and the name.
        let next = lines.next().unwrap_or_default();
        let Some(tab) = next.iter().position(|byte| *byte == b'\t') else { continue };
        let about = String::from_utf8_lossy(&next[..tab]);
        let id = about.split(' ').nth(1).unwrap_or_default().to_owned();
        found.push((id, &next[tab + 1..], None));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_git_says_how_large_each_file_was() {
        let more = |size: u32| {
            format!("  ctime: 1:2\n  mtime: 1:2\n  dev: 57\tino: 3\n  uid: 1\tgid: 1\n  size: {size}\tflags: 0\n")
        };
        let listed = format!("100644 01ab 0\ta\nb\0{}100755 02 0\tc\0{}", more(12), more(0));
        let known = parse(listed.as_bytes());
        let some = |size: &str| Some(size.to_string());
        assert_eq!(known, [("01ab".into(), &b"a\nb"[..], some("12")), ("02".into(), b"c", some("0"))]);
        assert_eq!(parse(b"100644 01ab 0\ta\0in other words"), [("01ab".into(), &b"a"[..], None)]);
        assert_eq!(parse(b""), []);
    }
}
