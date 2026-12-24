//! What a person is told while conversations are still to come: a message among those of the team, in Activity, in the
//! words with which the app starts. It goes with the last of them.

use crate::{App, announcements, error::log};
use api::{
    Time,
    announcements::{Announcement, Words},
};
use std::time::Duration;

/// Those of a small journal are here before anybody could read it.
const SOON: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Reason {
    /// They come, one after the other.
    Long,
    /// The disk lacks so many bytes for them.
    NoRoom(u64),
}

#[derive(Clone, Copy)]
pub(super) struct Notice {
    reason: Reason,
    since: Time,
}

/// Why some are still to come after so long, unless that is nothing to speak of.
pub(super) fn reason(all_here: bool, lacks: u64, after: Duration) -> Option<Reason> {
    match lacks {
        _ if all_here => None,
        0 => (after >= SOON).then_some(Reason::Long),
        lacks => Some(Reason::NoRoom(lacks)),
    }
}

/// Has clients show this, and nothing else of it.
pub(super) fn tell(app: &'static App, reason: Option<Reason>) {
    if app.coming.say(reason.map(|reason| Notice { reason, since: Time::now() }))
        && let Err(error) = app.write(announcements::changed)
    {
        log!("import: nobody is told how far it is: {error:?}");
    }
}

impl Notice {
    /// Whether it says the same.
    pub(super) fn is_like(&self, other: &Self) -> bool {
        match (self.reason, other.reason) {
            (Reason::NoRoom(one), Reason::NoRoom(other)) => gigabytes(one) == gigabytes(other),
            (one, other) => one == other,
        }
    }

    pub(super) fn announcement(&self) -> Announcement {
        // No name of the file of the team has a colon.
        let (id, en, fr) = match self.reason {
            Reason::Long => (
                "local:conversations-coming",
                [
                    "Bringing your conversations into the new version",
                    "This happens once and can take a few minutes. One that you open comes first. Until all are here, search and usage know only some of them.",
                ]
                .map(String::from),
                [
                    "Reprise de vos conversations par la nouvelle version",
                    "Cela n'arrive qu'une fois et peut prendre quelques minutes. Celle que vous ouvrez passe d'abord. D'ici là, la recherche et l'usage n'en connaissent qu'une partie.",
                ]
                .map(String::from),
            ),
            Reason::NoRoom(lacks) => {
                let more = gigabytes(lacks);
                let en = format!(
                    "Not all your conversations are in the new version yet. Free {more} GB, and the others come in."
                );
                let fr = format!(
                    "Vos conversations ne sont pas encore toutes dans la nouvelle version. Libérez {more} Go et les autres arrivent."
                );
                (
                    "local:conversations-need-room",
                    ["The disk is nearly full".into(), en],
                    ["Le disque est presque plein".into(), fr],
                )
            }
        };
        let words = |[title, body]: [String; 2]| Words { title, body };
        Announcement {
            id: id.into(),
            at: self.since.iso(),
            channels: None,
            min_version: None,
            max_version: None,
            expires: None,
            url: None,
            text: [("en".into(), words(en)), ("fr".into(), words(fr))].into(),
        }
    }
}

fn gigabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1 << 30)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_speaks_only_of_what_lasts() {
        let [soon, later] = [1, 60].map(Duration::from_secs);
        assert_eq!([soon, later].map(|after| reason(false, 0, after)), [None, Some(Reason::Long)]);
        assert_eq!(reason(false, 5, soon), Some(Reason::NoRoom(5)), "that does not pass by itself");
        assert_eq!([0, 5].map(|lacks| reason(true, lacks, later)), [None, None]);
    }

    #[test]
    fn it_says_how_much_is_to_be_freed() {
        let [one, same, more] = [(2 << 30) - 5, 2 << 30, (2 << 30) + 1]
            .map(|lacks| Notice { reason: Reason::NoRoom(lacks), since: Time(0) });
        assert!(one.is_like(&same) && !one.is_like(&more));
        let said = more.announcement();
        assert!(said.text["en"].body.contains("Free 3 GB") && said.text["fr"].body.contains("Libérez 3 Go"));
        assert_eq!(said.at, "1970-01-01T00:00:00Z");
    }
}
