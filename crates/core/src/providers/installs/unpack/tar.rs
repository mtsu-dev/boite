//! A tar is a block of 512 bytes about each file, then the file, filled up to whole blocks.

use super::Wanted;
use anyhow::{Context, Result, bail, ensure};
use std::io::{self, Read};

const BLOCK: usize = 512;
/// How long a name may be that has an entry of its own.
const LONGEST: u64 = 1 << 20;

/// What an entry says of itself.
struct Head([u8; BLOCK]);

pub fn unpack(mut tar: impl Read, wanted: &mut Wanted) -> Result<()> {
    // A name that is too long for a head has an entry of its own, before that of its file.
    let mut long = None;
    while let Some(head) = Head::read(&mut tar)? {
        let size = head.size()?;
        let filled = size.next_multiple_of(BLOCK as u64);
        let mut body = tar.by_ref().take(filled);
        match head.kind() {
            kind @ (b'x' | b'g' | b'L') => {
                ensure!(size <= LONGEST, "the archive name metadata exceeds 1 MiB");
                let mut text = vec![0; size as usize];
                body.read_exact(&mut text).context("the archive ends in the middle of an entry")?;
                match kind {
                    b'x' => long = path(&text).or(long),
                    b'L' => long = Some(text.split(|byte| *byte == 0).next().unwrap_or_default().into()),
                    // What holds for every file after it names none.
                    _ => {}
                }
            }
            kind => {
                let name = long.take().unwrap_or_else(|| head.name());
                let file = if kind == b'5' { None } else { wanted.take(&name)? };
                if let Some(file) = file {
                    ensure!(matches!(kind, b'0' | 0 | b'7'), "{} is not a plain file", file.path);
                    wanted.write(body.by_ref().take(size), size, file)?;
                }
            }
        }
        let left = body.limit();
        ensure!(io::copy(&mut body, &mut io::sink())? == left, "the archive ends in the middle of an entry");
    }
    Ok(())
}

impl Head {
    /// `None` at the end, which is an empty block or nothing at all.
    fn read(tar: &mut impl Read) -> Result<Option<Self>> {
        let mut head = vec![];
        tar.take(BLOCK as u64).read_to_end(&mut head)?;
        if head.iter().all(|byte| *byte == 0) {
            return Ok(None);
        }
        let Ok(head) = head.try_into() else { bail!("the archive ends in the middle of an entry") };
        let head = Self(head);
        // The sum counts its own eight bytes as spaces.
        let sum =
            head.0.iter().enumerate().map(|(at, byte)| if (148..156).contains(&at) { 32 } else { u64::from(*byte) });
        ensure!(
            sum.sum::<u64>() == number(&head.0[148..156])?,
            "the archive is not a tar archive: a header checksum does not match"
        );
        Ok(Some(head))
    }

    fn kind(&self) -> u8 {
        self.0[156]
    }

    fn size(&self) -> Result<u64> {
        number(&self.0[124..136])
    }

    fn name(&self) -> Vec<u8> {
        let (before, name) = (text(&self.0[345..500]), text(&self.0[..100]));
        // Only this kind of tar has the first half of a name there.
        if text(&self.0[257..262]) != b"ustar" || before.is_empty() { name.into() } else { [before, name].join(&b'/') }
    }
}

fn text(field: &[u8]) -> &[u8] {
    field.split(|byte| *byte == 0).next().unwrap_or_default()
}

/// Octal digits, or the bytes of the number itself when the first says so with its highest bit.
fn number(field: &[u8]) -> Result<u64> {
    let found = if field[0] & 0x80 == 0 {
        let digits = str::from_utf8(text(field)).unwrap_or("?").trim();
        if digits.is_empty() { Some(0) } else { u64::from_str_radix(digits, 8).ok() }
    } else {
        let mut bytes = field[1..].iter().map(|byte| u64::from(*byte));
        bytes.try_fold(u64::from(field[0] & 0x7f), |sum, byte| sum.checked_mul(256)?.checked_add(byte))
    };
    found.filter(|number| *number < 1 << 53).context("the archive holds an invalid tar number")
}

/// The path among the lines of an entry about the next one, each of which is `length name=value`.
fn path(lines: &[u8]) -> Option<Vec<u8>> {
    let text = |line: &[u8]| Some(line.splitn(2, |byte| *byte == b' ').nth(1)?.strip_prefix(b"path=")?.to_vec());
    lines.split(|byte| *byte == b'\n').find_map(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::file::InstallFile;
    use std::{env, fs, process};

    /// An entry whose head says `size` of it, in octal digits as a rule.
    fn entry(name: &str, kind: u8, size: &str, body: &[u8]) -> Vec<u8> {
        let mut head = [0; BLOCK];
        head[..name.len()].copy_from_slice(name.as_bytes());
        head[124..124 + size.len()].copy_from_slice(size.as_bytes());
        head[156] = kind;
        head[148..156].fill(b' ');
        let sum: u64 = head.iter().map(|byte| u64::from(*byte)).sum();
        head[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        let mut entry = [&head, body].concat();
        entry.resize(entry.len().next_multiple_of(BLOCK), 0);
        entry
    }

    #[test]
    fn a_tar_is_read_as_far_as_it_is_one() {
        let into = env::temp_dir().join(format!("boite-tar-{}", process::id()));
        let _ = fs::remove_dir_all(&into);
        let file = InstallFile { path: "tool/run".into(), bytes: 3 };
        let read = |tar: Vec<u8>| {
            let mut wanted = Wanted { missing: vec![&file], into: &into };
            unpack(&*tar, &mut wanted).map(|()| wanted.missing.is_empty()).map_err(|error| error.to_string())
        };
        // A long name has an entry of its own, which goes through the same check as any other.
        assert_eq!(read([entry("L", b'L', "10", b"tool/run"), entry("tool/r", b'0', "3", b"run")].concat()), Ok(true));
        assert_eq!(fs::read(into.join("tool/run")).unwrap(), b"run");
        let far = [entry("L", b'L', "11", b"../../out"), entry("out", b'0', "3", b"run")].concat();
        assert!(read(far).unwrap_err().contains("escapes its directory"));

        let mut whole = entry("other", b'0', "3", b"run");
        whole.truncate(BLOCK + 3);
        let mut changed = entry("other", b'0', "3", b"run");
        changed[0] = b'a';
        let large = entry("L", b'L', "4000001", b"");
        for (tar, why) in [
            (entry("other", b'0', "0000000000z", b"run"), "the archive holds an invalid tar number"),
            (whole, "the archive ends in the middle of an entry"),
            (changed, "a header checksum does not match"),
            (large, "the archive name metadata exceeds 1 MiB"),
        ] {
            let refused = read(tar).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        fs::remove_dir_all(into).unwrap();
    }
}
