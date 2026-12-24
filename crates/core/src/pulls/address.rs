//! Where a pull request is: its repository, on the one host `gh` speaks to, and its number.

use crate::error::{Result, refuse};
use std::env;

const GITHUB: &str = "github.com";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Repository {
    pub host: String,
    /// `owner/name`.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub repository: Repository,
    pub number: u64,
}

/// The one `gh` speaks to.
pub fn host() -> String {
    env::var("GH_HOST").ok().filter(|host| !host.is_empty()).unwrap_or(GITHUB.into()).to_lowercase()
}

impl Address {
    /// Of `https://host/owner/name/pull/1`, and whatever a browser adds after it.
    pub fn of(url: &str) -> Option<Self> {
        let rest = url.trim().strip_prefix("https://")?;
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let [host, owner, name, "pull", number] = rest.trim_end_matches('/').split('/').collect::<Vec<_>>()[..] else {
            return None;
        };
        let number = number.parse().ok().filter(|_| number.bytes().all(|byte| byte.is_ascii_digit()))?;
        Some(Self { repository: Repository::new(host, owner, name)?, number }).filter(|address| address.number > 0)
    }

    /// Of what somebody gave, who hears what is wrong with it.
    pub fn given(url: &str) -> Result<Self> {
        let Some(address) = Self::of(url) else {
            refuse!("pull request url must be https://host/owner/repository/pull/number");
        };
        let host = host();
        if address.repository.host != host {
            refuse!("pull request host must be {host}");
        }
        Ok(address)
    }

    pub fn url(&self) -> String {
        format!("https://{}/{}/pull/{}", self.repository.host, self.repository.path, self.number)
    }
}

impl Repository {
    fn new(host: &str, owner: &str, name: &str) -> Option<Self> {
        let plain = |text: &str| {
            let part = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
            // A repository can be called `.github`.
            (1..=100).contains(&text.len()) && text.bytes().all(part) && ![".", ".."].contains(&text)
        };
        let found = [host, owner, name].into_iter().all(plain) && !host.starts_with('.');
        found.then(|| Self { host: host.to_lowercase(), path: format!("{owner}/{name}") })
    }

    /// Of the address of a remote, in any of the forms git takes.
    pub fn of_remote(url: &str) -> Option<Self> {
        let rest = match url.split_once("://") {
            Some(("https" | "http" | "ssh" | "git", rest)) => rest.into(),
            Some(_) => return None,
            None => url.replacen(':', "/", 1),
        };
        let rest = rest.split_once('@').map_or(rest.as_str(), |(_, rest)| rest);
        let mut parts = rest.trim_end_matches('/').split('/');
        let (host, owner, name) = (parts.next()?, parts.next()?, parts.next()?);
        let host = host.split(':').next().unwrap_or_default();
        Self::new(host, owner, name.strip_suffix(".git").unwrap_or(name)).filter(|_| parts.next().is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_that_of_a_pull_request() {
        let of = |url: &str| Address::of(url).map(|address| address.url());
        let plain = Some("https://github.com/o/r.js/pull/7".to_string());
        for same in ["/pull/7", "/pull/7/", "/pull/7?a=b#c", "/pull/7#issuecomment-1"] {
            assert_eq!(of(&format!(" https://GitHub.com/o/r.js{same}")), plain, "{same}");
        }
        for other in
            ["http://h/o/r/pull/7", "https://u:p@h/o/r/pull/7", "https://h:8/o/r/pull/7", "https://h/o/r/pull/0"]
        {
            assert_eq!(of(other), None, "{other}");
        }
        let hidden = "https://github.com/o/.github/pull/7";
        assert_eq!(of(hidden).as_deref(), Some(hidden));
        for other in
            ["https://h/o/r/pull/+7", "https://h/o/r/issues/7", "https://h/o/../pull/7", "https://h/o/r/pull/7/files"]
        {
            assert_eq!(of(other), None, "{other}");
        }
    }

    #[test]
    fn a_remote_names_its_repository() {
        let of = |url| Repository::of_remote(url).map(|found| format!("{} {}", found.host, found.path));
        for url in [
            "git@github.com:o/r.git",
            "https://github.com/o/r",
            "https://token@github.com/o/r.git/",
            "http://github.com:8080/o/r",
            "ssh://git@github.com:22/o/r.git",
            "ssh://git@github.com/o/r",
        ] {
            assert_eq!(of(url).as_deref(), Some("github.com o/r"), "{url}");
        }
        assert_eq!(of("git@github.com:o/.github.git").as_deref(), Some("github.com o/.github"));
        for url in ["/srv/git/r.git", "file:///srv/o/r", "../r", "C:\\r", "https://h/group/sub/r"] {
            assert_eq!(of(url), None, "{url}");
        }
    }
}
