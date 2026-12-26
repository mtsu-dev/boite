//! What a channel says of its newest release.
//!
//! A branch of the repository names its tag, and the release itself has the rest beside its files: `latest.json`, which
//! the desktop app reads too. Neither is signed. The archive is, and [nothing of it](super::sign) is used before that.

use super::{VERSION, channel};
use crate::{providers::newest, store, web};
use anyhow::{Context, Result, bail, ensure};
use api::update::{Blocked, Channel};
use hyper::StatusCode;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::HashMap, env};

const FEED: &str = "https://raw.githubusercontent.com/mtsu-dev/boite/refs/heads/desktop-feed-";
/// The first is where releases are. The second is where they were, which their addresses still say.
const DOWNLOADS: [&str; 2] =
    ["https://github.com/mtsu-dev/boite/releases/download", "https://github.com/beboite/boite/releases/download"];

/// The journal of this core, as releases count it: from 1000 on, for those below are of the Boite before it.
/// `scripts/ci/core-kind.ts` counts the same way.
pub const JOURNAL: usize = 1000 + store::VERSION;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    pub published_at: String,
    pub url: String,
    pub signature: String,
    /// The one it writes. It reads all those before.
    pub journal: usize,
    /// It follows the channel that this one was told to.
    pub keeps_channel: bool,
}

#[derive(Deserialize)]
struct Feed {
    tag: String,
}

#[derive(Deserialize)]
struct Latest {
    version: String,
    #[serde(default)]
    pub_date: String,
    #[serde(default)]
    journal_schema: usize,
    #[serde(default)]
    server_channel: bool,
    platforms: HashMap<String, Payload>,
}

#[derive(Deserialize)]
struct Payload {
    url: String,
    signature: String,
}

/// The processor this program is for, as people and archives call it.
pub const PROCESSOR: &str = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };

/// The same, and the line of `latest.json` for a server on it.
fn target() -> (&'static str, String) {
    (PROCESSOR, format!("linux-{}-server", env::consts::ARCH))
}

/// What a channel has for this Boite. `None` is nothing, or nothing new.
pub async fn newest(channel: Channel) -> Result<Option<Release>> {
    let name = if channel == Channel::Nightly { "nightly" } else { "stable" };
    let Some(Feed { tag }) = read(&format!("{FEED}{name}/latest.json")).await? else { return Ok(None) };
    let version = tag.strip_prefix('v').filter(|version| is_version(version) && channel::of(version) == channel);
    let version = version.with_context(|| format!("the {name} channel names {tag}, which is none of its releases"))?;
    if !is_news(version, channel) {
        return Ok(None);
    }
    let latest: Option<Latest> = read(&format!("{}/{tag}/latest.json", DOWNLOADS[0])).await?;
    latest.with_context(|| format!("{tag} is not published"))?.release(version)
}

async fn read<T: DeserializeOwned>(address: &str) -> Result<Option<T>> {
    let answer = web::read(address).await?;
    match answer.status() {
        StatusCode::OK => Ok(Some(serde_json::from_slice(answer.body())?)),
        StatusCode::NOT_FOUND => Ok(None),
        status => bail!("{address} answers {status}"),
    }
}

/// Three numbers and maybe more: it becomes a part of addresses.
fn is_version(text: &str) -> bool {
    let (numbers, rest) = text.split_once('-').unwrap_or((text, "0"));
    let numbers: Vec<_> = numbers.split('.').collect();
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "._-".contains(letter);
    numbers.len() == 3
        && numbers.iter().all(|one| one.parse::<u32>().is_ok())
        && !rest.is_empty()
        && rest.chars().all(is_plain)
}

/// Whether it is another Boite than this one, and a later one on the channel that this one is from.
fn is_news(version: &str, channel: Channel) -> bool {
    if channel == channel::of(&VERSION) { newest::is_newer(&VERSION, version) } else { version != *VERSION }
}

impl Latest {
    fn release(mut self, version: &str) -> Result<Option<Release>> {
        ensure!(self.version == version, "the release {version} says it is {}", self.version);
        let (arch, target) = target();
        // Those before there were servers have none.
        let Some(Payload { url, signature }) = self.platforms.remove(&target) else { return Ok(None) };
        let is_there = |from: &&str| url == format!("{from}/v{version}/boite-server_{version}_{arch}.zip");
        ensure!(DOWNLOADS.iter().any(is_there), "{url} is not where the server of {version} is");
        Ok(Some(Release {
            version: version.into(),
            published_at: self.pub_date,
            url,
            signature,
            journal: self.journal_schema,
            keeps_channel: self.server_channel,
        }))
    }
}

impl Release {
    /// Why it cannot follow this one: it reads no journal that is newer than its own.
    pub fn blocked(&self) -> Option<Blocked> {
        (self.journal < JOURNAL).then_some(Blocked { schema: self.journal, data: JOURNAL })
    }

    /// The one to bring, of this one, which was offered, and what the channel has since: an older one is what some cache
    /// still held.
    pub fn or_newer(self, found: Option<Self>) -> Self {
        let newer = |found: &Self| !newest::is_newer(&found.version, &self.version);
        found.filter(|found| found.blocked().is_none() && newer(found)).unwrap_or(self)
    }
}

/// A release, for the tests of what becomes of it.
#[cfg(test)]
pub fn offered(version: &str, journal: usize) -> Release {
    let empty = String::new;
    Release {
        version: version.into(),
        published_at: empty(),
        url: empty(),
        signature: empty(),
        journal,
        keeps_channel: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_of_the_journal_is_a_file_for_the_scripts_that_count_them() {
        let store = include_str!("../store/steps.rs");
        let steps = store.split_once("const STEPS: &[&str] = &[").unwrap().1.split_once("];").unwrap().0;
        assert_eq!(1000 + steps.matches("include_str!(").count(), JOURNAL);
    }

    #[test]
    fn a_release_is_told_from_what_somebody_else_wrote_there() {
        let latest = |url: &str| {
            let (_, target) = target();
            let said = serde_json::json!({ "version": "9.1.0", "journal_schema": JOURNAL,
                "platforms": { target: { "url": url, "signature": "c2ln" } } });
            serde_json::from_value::<Latest>(said).unwrap().release("9.1.0")
        };
        let good = format!("{}/v9.1.0/boite-server_9.1.0_{}.zip", DOWNLOADS[1], target().0);
        let release = latest(&good).unwrap().unwrap();
        assert_eq!((release.blocked(), release.keeps_channel), (None, false));
        assert!(latest(&good.replace("beboite", "somebody")).is_err());
        let old = Release { journal: 55, ..release };
        assert_eq!(old.blocked(), Some(Blocked { schema: 55, data: JOURNAL }));
        for (text, is_one) in [
            ("2.2.0", true),
            ("2.2.0-nightly.20261222.1", true),
            ("2.2", false),
            ("2.2.0-", false),
            ("2.2.0-../x", false),
        ] {
            assert_eq!(is_version(text), is_one, "{text}");
        }
    }
}
