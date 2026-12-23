//! The repository an agent works in, by the name that every clone of it has: `host/owner/name`. It is read from the
//! files of Git, for a question to a contact must start no program, and what an address may hold of a login stays here.

use crate::error::{Error, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};
use url::Url;

/// How many folders up a repository is looked for.
const UP: usize = 64;
const LARGEST: u64 = 1 << 20;
const LONGEST: usize = 2048;

/// That of a folder, or none.
pub fn remote(folder: &Path) -> Option<String> {
    let config = folder.ancestors().take(UP).find_map(git_folder)??.join("config");
    if fs::metadata(&config).ok()?.len() > LARGEST {
        return None;
    }
    named(&address(&fs::read_to_string(config).ok()?)?)
}

/// Where Git keeps what all the worktrees of a repository share. The inner none is a `.git` that leads nowhere.
fn git_folder(folder: &Path) -> Option<Option<PathBuf>> {
    let git = folder.join(".git");
    let kind = fs::metadata(&git).ok()?;
    if kind.is_dir() {
        return Some(Some(git));
    }
    let text = fs::read_to_string(&git).ok()?;
    let Some(there) = text.lines().find_map(|line| line.strip_prefix("gitdir:")) else { return Some(None) };
    let there = folder.join(there.trim());
    let common = fs::read_to_string(there.join("commondir")).ok().map(|common| there.join(common.trim()));
    Some(Some(common.unwrap_or(there)))
}

/// The address of `origin`, else that of the first remote.
fn address(config: &str) -> Option<String> {
    let (mut remote, mut first, mut origin) = (None, None, None);
    for line in config.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[') {
            let named = section.strip_suffix(']').and_then(|section| section.trim().split_once(char::is_whitespace));
            let named = named.filter(|(kind, _)| kind.eq_ignore_ascii_case("remote"));
            remote = named.map(|(_, name)| name.trim().trim_matches('"').to_owned());
        } else if let (Some(name), Some((key, value))) = (&remote, line.split_once('='))
            && key.trim().eq_ignore_ascii_case("url")
        {
            let value = value.trim().trim_matches('"').to_owned();
            if name == "origin" {
                origin = origin.or(Some(value));
            } else {
                first = first.or(Some(value));
            }
        }
    }
    origin.or(first)
}

/// `host/owner/name`, in small letters, of any address a clone was made from. None of a folder.
fn named(address: &str) -> Option<String> {
    let address = address.trim();
    if address.len() > LONGEST {
        return None;
    }
    let (host, path) = if address.contains("://") {
        let url = Url::parse(address).ok().filter(|url| url.scheme() != "file")?;
        (url.host_str()?.to_owned(), url.path().to_owned())
    } else {
        // As `ssh` writes it: `user@host:path`. One letter is a disk of Windows.
        let (host, path) = address.split_once(':').filter(|(_, path)| !path.starts_with('/'))?;
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        (Some(host).filter(|host| host.len() > 1)?.to_owned(), path.to_owned())
    };
    let path = path.replace('\\', "/");
    let path = path.trim_matches('/');
    let end = path.len().saturating_sub(4);
    let path = if path.is_char_boundary(end) && path[end..].eq_ignore_ascii_case(".git") { &path[..end] } else { path };
    let is_host = !host.is_empty() && host.bytes().all(|it| it.is_ascii_alphanumeric() || b".-".contains(&it));
    (is_host && !path.is_empty()).then(|| format!("{host}/{path}").to_lowercase())
}

/// The same as another core says it.
pub fn checked(remote: &str, field: &str) -> Result<String> {
    let remote = remote.trim().to_lowercase();
    let is_part = |part: &str, more: &[u8]| {
        let is_known = |it: u8| it.is_ascii_alphanumeric() || more.contains(&it);
        !part.is_empty() && part != "." && part != ".." && part.bytes().all(is_known)
    };
    let is_right = remote.split_once('/').is_some_and(|(host, path)| {
        host.split('.').all(|part| is_part(part, b"-")) && path.split('/').all(|part| is_part(part, b"._~%+@-"))
    });
    if is_right && remote.len() <= LONGEST {
        return Ok(remote);
    }
    let expected = "expected a normalized git remote, host/path such as github.com/owner/repo";
    Err(Error::Invalid(format!("{field}: {expected}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_clone_of_a_repository_has_one_name() {
        for (address, name) in [
            ("https://github.com/Owner/Repo.git", Some("github.com/owner/repo")),
            ("https://user:secret@github.com:8443/owner/repo/", Some("github.com/owner/repo")),
            ("ssh://git@github.com:22/owner/repo.git", Some("github.com/owner/repo")),
            ("git@github.com:owner/repo.git", Some("github.com/owner/repo")),
            ("github.com:owner/repo", Some("github.com/owner/repo")),
            ("C:\\code\\repo", None),
            ("C:/code/repo", None),
            ("/home/somebody/repo", None),
            ("file:///home/somebody/repo", None),
            ("../repo", None),
            ("https://github.com/", None),
        ] {
            assert_eq!(named(address).as_deref(), name, "{address}");
        }
    }

    #[test]
    fn origin_comes_before_the_others() {
        let config = "[core]\n\turl = no\n[remote \"fork\"]\n\turl = a:b/c\n[remote \"origin\"]\n\tfetch = +x\n\turl = \"d:e/f\"\n";
        assert_eq!(address(config).as_deref(), Some("d:e/f"));
        assert_eq!(address("[remote \"fork\"]\nurl = a:b/c\n[branch \"x\"]\nurl = no").as_deref(), Some("a:b/c"));
        assert_eq!(address("[core]\n\turl = no\n"), None);
    }

    #[test]
    fn what_another_core_says_is_no_path() {
        assert_eq!(checked(" GitHub.com/Owner/repo.js ", "it").unwrap(), "github.com/owner/repo.js");
        for wrong in ["github.com", "/etc/passwd", "github.com/../x", "a b/c", "github.com//x", "https://a/b", "x/y\n"]
        {
            assert!(checked(&format!("{wrong}/"), "it").is_err(), "{wrong}");
        }
    }
}
