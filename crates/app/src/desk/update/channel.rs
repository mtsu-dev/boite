//! Nightly is a choice that the owner confirms, and nobody else follows it. These files are those of the desktop app that
//! came before this window: `update-channel.json` has the channel, `nightly-consent.json` says that Nightly was asked
//! for, and `moved-to-release.json` that a program left it by itself.

use super::release::{channel_of, name};
use api::{Time, update::Channel};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{fs, io, path::Path};

const CHANNEL: &str = "update-channel.json";
const CONSENT: &str = "nightly-consent.json";
const MOVED: &str = "moved-to-release.json";

#[derive(Serialize, Deserialize)]
struct Consent {
    at: String,
    version: String,
}

/// When it left Nightly, and which version that was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub at: String,
    pub from: String,
    pub seen: bool,
}

fn read<T: DeserializeOwned>(folder: &Path, file: &str) -> Option<T> {
    serde_json::from_slice(&fs::read(folder.join(file)).ok()?).ok()
}

/// Whoever reads it never has half of it.
pub fn write(folder: &Path, file: &str, value: &impl Serialize) -> io::Result<()> {
    let part = folder.join(format!("{file}.tmp"));
    fs::write(&part, serde_json::to_vec(value)?)?;
    fs::rename(part, folder.join(file))
}

fn remove(folder: &Path, file: &str) -> io::Result<()> {
    match fs::remove_file(folder.join(file)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether the owner said that they want Nightly.
pub fn is_asked(folder: &Path) -> bool {
    read::<Consent>(folder, CONSENT).is_some_and(|said| !said.at.is_empty() && !said.version.is_empty())
}

/// The channel that this program follows from now on, and whether it left Nightly for that. `is_new` when nothing ever
/// ran on this folder: whoever starts with a nightly wants it.
pub fn settle(folder: &Path, version: &str, is_new: bool) -> (Channel, Option<Moved>) {
    let said: Option<String> = read(folder, CHANNEL);
    let channel = match said.as_deref() {
        Some("nightly") => Channel::Nightly,
        Some("stable") => Channel::Stable,
        _ => channel_of(version),
    };
    let moved = |moved: &Moved| !moved.seen;
    if channel == Channel::Stable || is_asked(folder) {
        return (channel, read(folder, MOVED).filter(moved));
    }
    if is_new && said.is_none() {
        // Where it cannot be written, it is asked again.
        let _ = follow(folder, channel, version);
        return (channel, None);
    }
    let left: Moved =
        read(folder, MOVED).unwrap_or_else(|| Moved { at: Time::now().iso(), from: version.into(), seen: false });
    let _ = write(folder, MOVED, &left).and_then(|()| write(folder, CHANNEL, &name(Channel::Stable)));
    (Channel::Stable, Some(left).filter(moved))
}

/// Writes down what the owner chose.
pub fn follow(folder: &Path, channel: Channel, version: &str) -> io::Result<()> {
    if channel == Channel::Nightly {
        write(folder, CONSENT, &Consent { at: Time::now().iso(), version: version.into() })?;
    }
    write(folder, CHANNEL, &name(channel))?;
    if channel == Channel::Stable { remove(folder, CONSENT) } else { Ok(()) }
}

/// The owner read that it left.
pub fn see(folder: &Path) -> io::Result<()> {
    let Some(moved) = read::<Moved>(folder, MOVED) else { return Ok(()) };
    write(folder, MOVED, &Moved { seen: true, ..moved })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_follows_nightly_without_having_asked() {
        let folder = std::env::temp_dir().join(format!("boite-channel-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let nightly = "2.3.0-nightly.20261226.1";
        let (channel, moved) = settle(&folder, nightly, false);
        assert_eq!((channel, moved.unwrap().from.as_str()), (Channel::Stable, nightly));
        see(&folder).unwrap();
        assert_eq!(settle(&folder, nightly, false), (Channel::Stable, None));
        follow(&folder, Channel::Nightly, nightly).unwrap();
        assert_eq!(settle(&folder, nightly, false), (Channel::Nightly, None));
        follow(&folder, Channel::Stable, nightly).unwrap();
        assert!(!is_asked(&folder));
        fs::remove_dir_all(&folder).unwrap();
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(settle(&folder, nightly, true), (Channel::Nightly, None), "whoever begins with one wants it");
        fs::remove_dir_all(&folder).unwrap();
    }
}
