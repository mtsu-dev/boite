//! What the update of Boite is at, and where each thing that happens leads. Nothing here does anything.

use super::release::Release;
use crate::error::{Result, refuse};
use api::update::{Channel, Phase};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Nobody looked yet.
    Idle,
    /// With what was offered before, when that failed.
    Checking(Option<(Release, String)>),
    Current,
    Available(Release),
    /// It could not read the journal.
    Blocked(Release),
    /// How many bytes there are, and how many there will be once that is known.
    Downloading(Release, (u64, u64)),
    /// It is on this disk, and something has to end first.
    Waiting(Release),
    Installing(Release),
    /// Without a release, looking for one is what failed.
    Failed(Option<Release>, String),
}

#[derive(Clone, Debug)]
pub enum Event {
    Look,
    Found(Option<Box<Release>>),
    /// Why nobody knows.
    Unknown(String),
    /// The owner wants this version.
    Install(String),
    /// Since that one was offered.
    Newer(Box<Release>),
    /// So many bytes, of so many.
    Received(u64, u64),
    Ready,
    /// Nothing is in the way any more.
    Quiet,
    Broke(String),
    Cancel,
    /// The owner wants another channel.
    Follow(Channel),
}

pub fn next(state: State, event: Event) -> Result<State> {
    use Event::{Broke, Cancel, Follow, Found, Install, Look, Newer, Quiet, Ready, Received, Unknown};
    use State::{Available, Blocked, Checking, Current, Downloading, Failed, Idle, Installing, Waiting};
    Ok(match (event, state) {
        (Look, state @ (Checking(_) | Downloading(..) | Waiting(_) | Installing(_))) => state,
        (Look, Failed(Some(release), why)) => Checking(Some((release, why))),
        (Look, Idle | Current | Available(_) | Blocked(_) | Failed(None, _)) => Checking(None),
        (Found(None), Checking(_)) => Current,
        (Found(Some(release)), Checking(failed)) => match failed {
            _ if release.blocked().is_some() => Blocked(*release),
            Some((before, why)) if before.version == release.version => Failed(Some(*release), why),
            _ => Available(*release),
        },
        (Unknown(why), Checking(_)) => Failed(None, why),
        (Install(version), Available(release) | Failed(Some(release), _)) if release.version == version => {
            Downloading(release, (0, 0))
        }
        // Another screen of the owner asked first, maybe for the one before.
        (Install(_), state @ (Downloading(..) | Waiting(_) | Installing(_))) => state,
        (Install(version), Blocked(release)) if release.version == version => refuse!(
            { "says": "update-old", "version": version },
            "Boite {version} is too old for the journal of this one. A later one of its channel may follow it."
        ),
        (Install(version), _) => refuse!(
            { "says": "update-other", "version": version },
            "Boite {version} is not what is offered now. Look again, then install that."
        ),
        (Newer(release), Downloading(..)) => Downloading(*release, (0, 0)),
        (Received(received, total), Downloading(release, _)) => Downloading(release, (received, total)),
        (Ready, Downloading(release, _)) => Waiting(release),
        (Quiet, Waiting(release)) => Installing(release),
        (Broke(why), Downloading(release, _) | Waiting(release) | Installing(release)) => Failed(Some(release), why),
        (Cancel, Downloading(release, _) | Waiting(release)) => Available(release),
        (Cancel, Installing(_)) => refuse!(
            { "says": "update-late" },
            "It is too late to stop: Boite comes back in a moment."
        ),
        (Follow(_), Downloading(release, _) | Waiting(release) | Installing(release)) => refuse!(
            { "says": "update-busy", "version": release.version },
            "An update to {} is under way: cancel it before changing the channel.",
            release.version
        ),
        (Follow(_), _) => Checking(None),
        // News of what is over.
        (Found(_) | Unknown(_) | Newer(_) | Received(..) | Ready | Quiet | Broke(_) | Cancel, state) => state,
    })
}

impl State {
    pub fn phase(&self) -> Phase {
        match self {
            Self::Idle => Phase::Idle,
            Self::Checking(_) => Phase::Checking,
            Self::Current => Phase::Current,
            Self::Available(_) => Phase::Available,
            Self::Blocked(_) => Phase::Blocked,
            Self::Downloading(..) => Phase::Downloading,
            Self::Waiting(_) => Phase::Waiting,
            Self::Installing(_) => Phase::Installing,
            Self::Failed(..) => Phase::Error,
        }
    }

    /// What is offered, or on its way.
    pub fn release(&self) -> Option<&Release> {
        match self {
            Self::Idle | Self::Checking(_) | Self::Current => None,
            Self::Failed(release, _) => release.as_ref(),
            Self::Available(release)
            | Self::Blocked(release)
            | Self::Downloading(release, _)
            | Self::Waiting(release)
            | Self::Installing(release) => Some(release),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::release::{JOURNAL, offered};

    #[test]
    fn every_event_leads_somewhere() {
        use Event::*;
        let (one, two) = (offered("1.0.0", JOURNAL), offered("2.0.0", JOURNAL));
        let (available, blocked) = (State::Available(one.clone()), State::Blocked(offered("3.0.0", JOURNAL - 1)));
        let failed = |release: &Release| State::Failed(Some(release.clone()), "no".into());
        let looks_again = State::Checking(Some((one.clone(), "no".into())));
        let nobody_knows = State::Failed(None, "no".into());
        let downloading = |bytes| State::Downloading(one.clone(), (bytes, 9));
        let (waiting, installing) = (State::Waiting(one.clone()), State::Installing(one.clone()));
        let want = |version: &str| Install(version.into());
        let started = |release: &Release| State::Downloading(release.clone(), (0, 0));
        let follow = || Follow(Channel::Nightly);
        let found = |release: &Release| Found(Some(release.clone().into()));
        let cases = [
            (State::Idle, Look, Some(State::Checking(None))),
            (State::Idle, follow(), Some(State::Checking(None))),
            (State::Checking(None), Found(None), Some(State::Current)),
            (State::Checking(None), found(&one), Some(available.clone())),
            (State::Checking(None), found(&offered("3.0.0", JOURNAL - 1)), Some(blocked.clone())),
            (State::Checking(None), Unknown("no".into()), Some(nobody_knows.clone())),
            (nobody_knows, want("1.0.0"), None),
            (blocked, want("3.0.0"), None),
            (available.clone(), want("2.0.0"), None),
            (available.clone(), want("1.0.0"), Some(started(&one))),
            // Why it failed stays until there is another one, or it is tried again.
            (failed(&one), Look, Some(looks_again.clone())),
            (looks_again.clone(), found(&one), Some(failed(&one))),
            (looks_again, found(&two), Some(State::Available(two.clone()))),
            (failed(&one), want("1.0.0"), Some(started(&one))),
            (downloading(0), Newer(two.clone().into()), Some(started(&two))),
            (downloading(0), Received(9, 9), Some(downloading(9))),
            (downloading(9), Look, Some(downloading(9))),
            (downloading(9), want("1.0.0"), Some(downloading(9))),
            (downloading(9), follow(), None),
            (downloading(9), Broke("no".into()), Some(failed(&one))),
            (downloading(9), Cancel, Some(available.clone())),
            (downloading(9), Ready, Some(waiting.clone())),
            (waiting.clone(), Cancel, Some(available.clone())),
            (waiting, Quiet, Some(installing.clone())),
            (installing.clone(), Cancel, None),
            (installing, Broke("no".into()), Some(failed(&one))),
            // Too late to mean anything.
            (available.clone(), Newer(two.into()), Some(available.clone())),
            (available.clone(), Received(9, 9), Some(available.clone())),
            (available.clone(), Quiet, Some(available.clone())),
            (State::Current, found(&one), Some(State::Current)),
        ];
        for (state, event, expected) in cases {
            let told = format!("{state:?}, {event:?}");
            assert_eq!(next(state, event).ok(), expected, "{told}");
        }
    }
}
