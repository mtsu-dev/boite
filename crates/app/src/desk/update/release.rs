//! Which release a channel offers: its feed names one, which describes its own packages.

use super::{Found, Source, Why, web::Web};
use api::update::Channel;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The journal that this one writes, as releases count it (`build.rs`).
const JOURNAL: &str = env!("BOITE_JOURNAL");

/// A package that can take the place of this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub version: String,
    pub address: String,
    pub signature: String,
}

#[derive(Deserialize)]
struct Feed {
    tag: String,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    /// One that does not say is not trusted with what is written here.
    #[serde(default)]
    journal_schema: u64,
    platforms: BTreeMap<String, Payload>,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(default)]
    signature: String,
    url: String,
}

pub fn channel_of(version: &str) -> Channel {
    if version.contains("-nightly.") { Channel::Nightly } else { Channel::Stable }
}

pub const fn name(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "stable",
        Channel::Nightly => "nightly",
    }
}

/// Whether `next` can take the place of `ours`. Whoever goes to another channel goes to what it has, whatever its number.
fn follows(ours: &Version, next: &Version, channel: Channel) -> bool {
    channel_of(&next.to_string()) == channel
        && if channel_of(&ours.to_string()) == channel { next > ours } else { next != ours }
}

pub fn read(version: &str) -> Result<Version, Why> {
    Version::parse(version).map_err(|error| Why::Odd(format!("{version}: {error}")))
}

/// Looks for what the channel has now.
pub fn look(source: &Source, channel: Channel) -> Result<Found, Why> {
    let web = Web::new(source);
    let Feed { tag } = web.describes(&format!("{}{}/latest.json", source.feed, name(channel)))?;
    let (ours, next) = (read(&source.version)?, read(tag.strip_prefix('v').unwrap_or_default())?);
    if channel_of(&tag) != channel {
        return Err(Why::Odd(format!("{tag} is not of this channel")));
    }
    if !follows(&ours, &next, channel) {
        return Ok(Found::Current);
    }
    let from = source.releases.first().map_or("", |first| first);
    let said: Manifest = web.describes(&format!("{from}{tag}/latest.json"))?;
    let version = next.to_string();
    if said.version != version {
        let is_older = channel_of(&said.version) == channel_of(&source.version) && read(&said.version)? < ours;
        return Err(if is_older { Why::Older(said.version) } else { Why::Another(said.version) });
    }
    if said.journal_schema < JOURNAL.parse().unwrap_or(u64::MAX) {
        return Ok(Found::Blocked(version));
    }
    let platform = source.package.platform();
    let package = said.platforms.get(&platform);
    let Payload { signature, url } = package.ok_or_else(|| Why::Odd(format!("it has nothing for {platform}")))?;
    let is_its_own = source.releases.iter().any(|base| {
        let file = url.strip_prefix(&**base).and_then(|rest| rest.strip_prefix(&*tag)?.strip_prefix('/'));
        file.is_some_and(|file| !file.is_empty())
    });
    if !is_its_own {
        return Err(Why::Odd("its package is somewhere else".into()));
    }
    if signature.trim().is_empty() {
        return Err(Why::Unsigned);
    }
    Ok(Found::Offers(Offer { version, address: url.clone(), signature: signature.clone() }, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_goes_up_and_a_choice_goes_anywhere() {
        let is = |ours, next, channel| follows(&read(ours).unwrap(), &read(next).unwrap(), channel);
        let (stable, nightly) = (Channel::Stable, Channel::Nightly);
        assert!(is("2.2.0-beta.2", "2.2.0-beta.10", stable));
        assert!(is("2.2.0-beta.2", "2.2.0", stable));
        assert!(!is("2.2.0", "2.2.0", stable));
        assert!(!is("2.2.0", "2.1.9", stable));
        assert!(!is("2.2.0", "2.3.0-nightly.20261226.1", stable));
        assert!(is("2.3.0-nightly.20261226.1", "2.3.0-nightly.20261227.1", nightly));
        assert!(!is("2.3.0-nightly.20261226.1", "2.3.0-nightly.20261225.1", nightly));
        assert!(is("2.3.0-nightly.20261226.1", "2.2.0", stable), "who leaves Nightly may go back");
        assert!(is("2.2.0", "2.2.0-nightly.20261226.1", nightly));
    }
}
