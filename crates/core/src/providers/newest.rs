//! What is newest: versions compared, and what a publisher says of its last release.

use super::file::{Install, InstallFile, is_digest};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{cmp::Ordering, collections::BTreeMap};

/// The numbers first. A version with a tag, such as `1.2.0-beta.1`, comes before the same without.
pub fn compare(one: &str, other: &str) -> Ordering {
    let split = |version: &str| {
        let (numbers, tag) = version.split_once('-').unwrap_or((version, ""));
        let numbers = numbers.split('.').map(|part| leading(part).unwrap_or(0));
        let mut numbers: Vec<u64> = numbers.collect();
        while numbers.last() == Some(&0) {
            numbers.pop();
        }
        // `beta.10` comes after `beta.2`.
        let tag: Vec<_> = tag.split('.').map(|part| (part.parse::<u64>().ok(), part.to_string())).collect();
        (numbers, tag == [(None, String::new())], tag)
    };
    split(one).cmp(&split(other))
}

pub fn is_newer(than: &str, version: &str) -> bool {
    compare(version, than) == Ordering::Greater
}

fn leading(text: &str) -> Option<u64> {
    text.split(|letter: char| !letter.is_ascii_digit()).next()?.parse().ok()
}

/// The first version in whatever a program says of itself: `1.14.3`, or `2.0.0-beta.1`.
pub fn version_in(text: &str) -> Option<String> {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || "._+-".contains(letter);
    text.split(|letter: char| !is_part(letter)).find_map(|word| {
        let word = word.trim_start_matches('v').trim_end_matches('.');
        let numbers = word.split(['-', '+']).next()?.split('.');
        let whole = numbers.map(|number| number.parse::<u32>().ok()).collect::<Option<Vec<_>>>()?;
        (whole.len() >= 3).then(|| word.to_string())
    })
}

pub fn major(version: &str) -> Option<u32> {
    version.split('.').next()?.parse().ok()
}

/// What a publisher writes beside each of its releases.
#[derive(Deserialize)]
struct Manifest {
    version: Option<String>,
    platforms: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    binary: String,
    checksum: String,
    size: u64,
}

/// The same release as `pinned`, in the version that its publisher describes in `manifest`.
pub fn published(pinned: &Install, version: &str, manifest: &str) -> Result<Install> {
    let latest = pinned.latest.as_ref().context("nobody publishes it")?;
    let file = pinned.files.first().context("it has no file")?;
    let said: Manifest = serde_json::from_str(manifest)?;
    ensure!(said.version.is_none_or(|said| said == version), "the manifest of {version} is of another version");
    let entry = said.platforms.get(&latest.platform).with_context(|| format!("no {} in {version}", latest.platform))?;
    ensure!(entry.binary == file.path, "{version} brings {}, not {}", entry.binary, file.path);
    ensure!(is_digest(&entry.checksum) && entry.size > 0, "{version} has no digest or no size");
    Ok(Install {
        version: version.into(),
        url: latest.url.replace("{version}", version),
        sha256: entry.checksum.to_lowercase(),
        archive_bytes: entry.size,
        files: vec![InstallFile { path: file.path.clone(), bytes: entry.size }],
        ..pinned.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_have_an_order() {
        let sorted = ["0.9.9", "1.2.0-beta.2", "1.2.0-beta.10", "1.2", "1.2.1", "1.10.0", "2026.1.1"];
        for pair in sorted.windows(2) {
            assert!(is_newer(pair[0], pair[1]), "{pair:?}");
            assert!(!is_newer(pair[1], pair[0]), "{pair:?}");
        }
        assert_eq!(compare("1.2", "1.2.0"), Ordering::Equal);
    }

    #[test]
    fn a_version_is_found_in_whatever_a_program_says() {
        let version = |text| version_in(text);
        assert_eq!(version("opencode 1.14.3 (linux-x64)").as_deref(), Some("1.14.3"));
        assert_eq!(version("v2.0.0-beta.1").as_deref(), Some("2.0.0-beta.1"));
        assert_eq!(version("Version: 1.4.13-R6996.1.").as_deref(), Some("1.4.13-R6996.1"));
        assert_eq!(version("built on 2026.10 for glibc 2.31"), None);
        assert_eq!(version(""), None);
    }
}
