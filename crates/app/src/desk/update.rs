//! The next Boite of this computer: what is newer, bringing it, proving who made it, and putting it in the place of this
//! one. Nothing is replaced before its signature was checked, nor while the core still works.

mod allowed;
mod channel;
mod place;
mod release;
#[cfg_attr(target_arch = "wasm32", path = "../browser/seal.rs")]
mod seal;
mod shelf;
// The one check of a signature that Boite has, which its servers bring their releases with.
#[cfg(not(target_arch = "wasm32"))]
#[path = "../../../core/src/update/sign.rs"]
mod sign;
#[cfg_attr(target_arch = "wasm32", path = "../browser/stop.rs")]
pub mod stop;
mod updater;
#[cfg_attr(target_arch = "wasm32", path = "../browser/feed.rs")]
mod web;
mod why;

pub use channel::Moved;
pub use place::{Next, Package};
pub use updater::Updater;
pub use why::Why;

use super::release;
use api::{
    Time,
    update::{AppPhase, AppStatus, Channel},
};
use release::Offer;
pub use release::channel_of;
use std::time::Duration;

/// Where the releases of this program come from, and whose they are.
#[derive(Clone, Debug)]
pub struct Source {
    /// The version there is.
    pub version: String,
    /// How it was installed.
    pub package: Package,
    /// What the address of the feed of a channel begins with. The name of the channel follows.
    pub feed: String,
    /// What the address of a release begins with. Its tag follows. The first is asked, a file may come from any.
    pub releases: Vec<String>,
    /// The public key they are signed with.
    pub key: String,
    /// How long after its start the window looks by itself, then from time to time. `None` when it never does.
    pub soon: Option<Duration>,
    /// How long after the core was at work it is asked again to make room, with nobody there.
    pub again: Duration,
}

/// GitHub counts none of what is asked there.
const FEED: &str = "https://raw.githubusercontent.com/mtsu-dev/boite/refs/heads/desktop-feed-";
/// The repository had another owner once, whom older releases name.
const RELEASES: [&str; 2] =
    ["https://github.com/mtsu-dev/boite/releases/download/", "https://github.com/beboite/boite/releases/download/"];
const SOON: Duration = Duration::from_secs(8);
const AGAIN: Duration = Duration::from_secs(5 * 60);

impl Source {
    /// That of the program that runs. Nothing when no package brought it: whoever built it has the next one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn of_this() -> Option<Self> {
        if cfg!(debug_assertions) {
            return None;
        }
        let package = Package::of_this()?;
        // A package that is only tried has a feed and a key of its own, which are part of it.
        let (feed, key) = (option_env!("BOITE_UPDATE_FEED"), option_env!("BOITE_UPDATE_KEY"));
        let releases = feed.map_or(RELEASES.map(String::from).to_vec(), |feed| vec![format!("{feed}releases/")]);
        Some(Self {
            version: release().into(),
            package,
            feed: feed.unwrap_or(FEED).into(),
            releases,
            key: key.map(String::from).or_else(|| sign::key().ok())?,
            soon: Some(SOON),
            again: AGAIN,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    /// Nothing is newer.
    Current,
    /// What is newer cannot read what this one wrote.
    Blocked,
    Available,
    Downloading,
    /// It is here, and signed.
    Ready,
    /// For the core to hand over its work.
    Waiting,
    Installing,
    Failed,
}

/// How far the next Boite is.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub phase: Phase,
    pub current: String,
    pub version: Option<String>,
    pub channel: Channel,
    pub received: u64,
    pub total: Option<u64>,
    /// What went wrong last. It goes with the next thing that goes well.
    pub why: Option<Why>,
    pub checked: Option<Time>,
    /// It left Nightly by itself, and nobody said that they saw it.
    pub moved: Option<Moved>,
}

impl State {
    pub const fn is_busy(&self) -> bool {
        matches!(self.phase, Phase::Checking | Phase::Downloading | Phase::Waiting | Phase::Installing)
    }

    /// The channel that the program itself is of.
    pub fn own(&self) -> Channel {
        channel_of(&self.current)
    }

    /// The same for the owner's other machines, which have a word for all but one of these.
    pub fn told(&self) -> AppStatus {
        let phase = match self.phase {
            Phase::Idle => AppPhase::Idle,
            Phase::Checking => AppPhase::Checking,
            Phase::Current | Phase::Blocked => AppPhase::Current,
            Phase::Available => AppPhase::Available,
            Phase::Downloading => AppPhase::Downloading,
            Phase::Ready => AppPhase::Ready,
            Phase::Waiting => AppPhase::Waiting,
            Phase::Installing => AppPhase::Installing,
            Phase::Failed => AppPhase::Error,
        };
        AppStatus {
            phase,
            current_version: self.current.clone(),
            version: self.version.clone().filter(|_| self.phase != Phase::Blocked),
            channel: self.channel,
            received: self.received,
            total: self.total,
            error: self.why.as_ref().map(ToString::to_string),
        }
    }
}

/// What a person, or the time, asks of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The time came to look again, and to install by itself where the person wants that.
    Tick,
    Look,
    /// Follows that channel, and brings what it has. Whoever asks for Nightly said that they know what it is.
    Follow(Channel),
    Bring,
    /// Has the core hand over its work, then installs what is here.
    Install,
    /// The same with nobody there, unless something works.
    Alone,
    Cancel,
    /// The person read that it left Nightly.
    Seen,
}

/// What comes of it, from wherever it is done.
pub enum Heard {
    Looked(Result<Found, Why>),
    /// This many bytes are here, of so many.
    Has(u64, Option<u64>),
    Brought(Result<u64, Why>),
    /// The core takes no more work. There is no way back.
    Installs,
    /// Nothing was replaced, and maybe why.
    Stays(Option<Why>),
    /// The core was at work when nobody was there, a while ago.
    Again,
    /// The next one is there. This one leaves, and may have to start it.
    Installed(Option<Next>),
    /// Another machine of the owner asks for this version.
    Wanted(String),
}

impl Heard {
    /// Why nothing came of it.
    pub const fn failed(&self) -> Option<&Why> {
        match self {
            Self::Looked(Err(why)) | Self::Brought(Err(why)) | Self::Stays(Some(why)) => Some(why),
            _ => None,
        }
    }
}

pub enum Found {
    Current,
    Blocked(String),
    /// Also how many bytes it has, when it is here already.
    Offers(Offer, Option<u64>),
}
