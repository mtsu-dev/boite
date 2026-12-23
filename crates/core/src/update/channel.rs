//! The channel that a server follows, in a file of the data folder that every Boite reads.
//!
//! Nightly takes a confirmation. A nightly without one, as the first servers were, goes to Release when it starts, and
//! a second file says so for good. What is left of that move, the release to install, is told by the first.

use crate::{
    disk::write_private,
    error::log,
    settings::experiments::{Build, build},
};
use anyhow::Result;
use api::{
    Time,
    update::{Channel, Moved},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

const FILE: &str = "server-update-channel.json";
const MOVED: &str = "server-moved-to-release.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Chosen {
    pub channel: Channel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent: Option<Consent>,
    /// It still is the nightly that it left with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving: Option<Moved>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Consent {
    at: String,
    version: String,
}

/// The channel that a build is from.
pub fn of(version: &str) -> Channel {
    if build(version) == Build::Nightly { Channel::Nightly } else { Channel::Stable }
}

/// When it left Nightly by itself, if it ever did.
pub fn moved(dir: &Path) -> Option<Moved> {
    serde_json::from_slice(&fs::read(dir.join(MOVED)).ok()?).ok()
}

/// What a Boite of this `version` follows from its start on.
pub fn settle(dir: &Path, version: &str) -> Chosen {
    let kept = fs::read(path(dir)).ok().and_then(|text| serde_json::from_slice::<Chosen>(&text).ok());
    let chosen = next(kept.as_ref(), version);
    if kept.as_ref() != Some(&chosen) && (kept.is_some() || chosen.moving.is_some()) {
        note(write(dir, &chosen));
    }
    if let Some(moving) = chosen.moving.as_ref().filter(|_| moved(dir).is_none()) {
        note(
            serde_json::to_vec(moving).map_err(Into::into).and_then(|text| Ok(write_private(&dir.join(MOVED), &text)?)),
        );
        log!(Info, "{version} followed Nightly without the owner's consent; it now follows Release");
    }
    chosen
}

fn next(kept: Option<&Chosen>, version: &str) -> Chosen {
    let now = || Time::now().iso();
    let consent = || Some(Consent { at: now(), version: version.into() });
    match kept {
        // Boite never writes that without a consent: a person did, which is one.
        Some(Chosen { channel: Channel::Nightly, consent: None, .. }) => {
            Chosen { channel: Channel::Nightly, consent: consent(), moving: None }
        }
        // It is a release by now.
        Some(chosen) if of(version) == Channel::Stable => Chosen { moving: None, ..chosen.clone() },
        Some(chosen) => chosen.clone(),
        None if of(version) == Channel::Nightly => {
            Chosen { moving: Some(Moved { at: now(), from: version.into() }), ..Chosen::default() }
        }
        None => Chosen::default(),
    }
}

/// The owner chose, so nothing installs by itself any more.
pub fn choose(dir: &Path, channel: Channel, before: &Chosen, version: &str) -> Result<Chosen> {
    let said = || Consent { at: Time::now().iso(), version: version.into() };
    let consent = (channel == Channel::Nightly).then(|| before.consent.clone().unwrap_or_else(said));
    let chosen = Chosen { channel, consent, moving: None };
    write(dir, &chosen)?;
    Ok(chosen)
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

fn write(dir: &Path, chosen: &Chosen) -> Result<()> {
    Ok(write_private(&path(dir), &serde_json::to_vec(chosen)?)?)
}

/// It goes on as if it were written, and the next start writes it.
fn note(done: Result<()>) {
    if let Err(error) = done {
        log!("the channel of this Boite could not be kept: {error:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nightly_that_nobody_chose_goes_to_release_once() {
        let dir = std::env::temp_dir().join(format!("boite-channel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let nightly = "2.2.0-nightly.20261222.1";
        assert_eq!(settle(&dir, "2.2.0").channel, Channel::Stable);
        assert!(!path(&dir).exists(), "a release has nothing to say");

        let left = settle(&dir, nightly);
        assert_eq!(left.moving.as_ref().unwrap().from, nightly);
        assert_eq!((left.channel, moved(&dir)), (Channel::Stable, left.moving.clone()));
        assert_eq!(settle(&dir, nightly), left, "the next start goes on with it");
        assert_eq!(settle(&dir, "2.2.0").moving, None);
        assert!(moved(&dir).is_some(), "that stays known");

        let chosen = choose(&dir, Channel::Nightly, &left, nightly).unwrap();
        assert_eq!(settle(&dir, nightly), chosen);
        assert_eq!(choose(&dir, Channel::Nightly, &chosen, "3.0.0").unwrap(), chosen, "it was said once");
        fs::write(path(&dir), r#"{"channel":"nightly"}"#).unwrap();
        assert!(settle(&dir, nightly).consent.is_some());
        fs::write(path(&dir), "{").unwrap();
        assert_eq!(settle(&dir, "2.2.0"), Chosen::default());
        fs::remove_dir_all(dir).unwrap();
    }
}
