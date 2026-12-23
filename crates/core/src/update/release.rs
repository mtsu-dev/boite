//! What a channel says of its newest release: one small file for each system, signed with a key that never leaves
//! whoever ships it.
//!
//! Its first line is the signature, and the rest is what is signed.

use super::VERSION;
use crate::{
    providers::{Archive, newest},
    store,
};
use anyhow::{Context, Result, anyhow, ensure};
use api::update::{Blocked, Channel};
use base64::{Engine, prelude::BASE64_STANDARD};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use std::env;

/// The files of this core only. No other Boite is served from there.
const FEED: &str = "https://raw.githubusercontent.com/mtsu-dev/boite/boite3-feed";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    channel: String,
    target: String,
    pub published_at: String,
    /// The oldest journal it reads, and the one it writes.
    pub journal: (usize, usize),
    /// How it talks to the host. Agents outlive an update to one that says the same.
    pub host: u32,
    #[serde(flatten)]
    pub install: Archive,
}

/// What signs the releases for this program, `None` when it was built to be nobody's update.
pub fn key() -> Option<Vec<u8>> {
    let built = option_env!("BOITE_UPDATE_KEY").map(String::from);
    // A program for the world never asks its surroundings whom it trusts.
    let key = if cfg!(debug_assertions) { env::var("BOITE_UPDATE_KEY").ok().or(built) } else { built };
    BASE64_STANDARD.decode(key?).ok()
}

fn name(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "boite3",
        Channel::Nightly => "boite3-nightly",
    }
}

/// The system and the processor this program is for.
pub fn target() -> String {
    format!("{}-{}", env::consts::OS, env::consts::ARCH)
}

pub fn address(channel: Channel) -> String {
    format!("{FEED}/{}-{}", name(channel), target())
}

/// What `text` says, if `key` signed it and it is meant for this program.
pub fn read(text: &str, key: &[u8], channel: Channel) -> Result<Release> {
    let (signature, said) = text.split_once('\n').context("it is not signed")?;
    let signature = BASE64_STANDARD.decode(signature.trim()).context("it is not signed")?;
    let signed = UnparsedPublicKey::new(&ED25519, key).verify(said.as_bytes(), &signature);
    signed.map_err(|_| anyhow!("its signature is not the one of Boite"))?;
    let release: Release = serde_json::from_str(said)?;
    let (whose, target) = (name(channel), target());
    ensure!(release.channel == whose && release.target == target, "it is not for {whose} on {target}");
    match release.install.fault() {
        Some((field, expected)) => Err(anyhow!("{field} should be {expected}")),
        None => Ok(release),
    }
}

impl Release {
    /// Whether it is another Boite than this one, and a later one on the `same` channel.
    pub fn is_news(&self, same: bool) -> bool {
        let theirs = &self.install.version;
        if same { newest::is_newer(&VERSION, theirs) } else { **theirs != **VERSION }
    }

    /// The one to bring, of this one, which was offered, and what the channel has since: an older one is what some cache
    /// still held.
    pub fn or_newer(self, found: Option<Self>) -> Self {
        let newer = |found: &Self| !newest::is_newer(&found.install.version, &self.install.version);
        found.filter(|found| found.blocked().is_none() && newer(found)).unwrap_or(self)
    }

    /// Why it cannot follow this one.
    pub fn blocked(&self) -> Option<Blocked> {
        let (oldest, schema) = self.journal;
        let data = store::VERSION;
        (!(oldest..=schema).contains(&data)).then_some(Blocked { schema, data })
    }
}

/// A release, for the tests of what becomes of it.
#[cfg(test)]
pub fn offered(version: &str, journal: (usize, usize)) -> Release {
    let install = Archive {
        version: version.into(),
        ..serde_json::from_str(r#"{"version":"","url":"","sha256":"","archiveBytes":1,"files":[]}"#).unwrap()
    };
    Release {
        channel: name(Channel::Stable).into(),
        target: target(),
        published_at: String::new(),
        journal,
        host: 1,
        install,
    }
}
