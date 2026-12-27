//! Why the next Boite does not come. Each reason has its own words, and none of them leaves anything half done.

use crate::{texts::Text, words::Words};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its server cannot be reached, or answers something else.
    Away(String),
    /// Nothing comes from it any more.
    Silent,
    /// The connection ended before the package did.
    Cut,
    Unsigned,
    /// Another key signed it.
    Stranger,
    /// Its key signed something else.
    Altered,
    /// It is signed, and is that older version.
    Older(String),
    /// It is signed, and is that version in the place of the one that was offered.
    Another(String),
    /// What describes it makes no sense.
    Odd(String),
    /// The administrator of the machine, in this file.
    Forbidden(String),
    /// Nobody said that they want Nightly.
    Unasked,
    /// The core did not end.
    Core,
    /// The person who has the rights did not give them.
    Refused,
    /// It was started for that version, which is not what runs now.
    Unfinished(String),
    /// The computer did not take it.
    Place(String),
}

const AWAY: Text =
    Text("The releases of Boite cannot be reached: {}", "Les versions de Boite sont injoignables\u{a0}: {}");
const SILENT: Text = Text(
    "The download stopped: nothing came for 30 seconds.",
    "Le téléchargement s'est arrêté\u{a0}: rien n'est arrivé pendant 30 secondes.",
);
const CUT: Text = Text(
    "The download was cut before its end. Nothing was replaced.",
    "Le téléchargement a été coupé avant la fin. Rien n'a été remplacé.",
);
const UNSIGNED: Text = Text(
    "This update is not signed. Nothing was replaced.",
    "Cette mise à jour n'est pas signée. Rien n'a été remplacé.",
);
const STRANGER: Text = Text(
    "This update is signed by a key that is not Boite's. Nothing was replaced.",
    "Cette mise à jour est signée par une clé qui n'est pas celle de Boite. Rien n'a été remplacé.",
);
const ALTERED: Text = Text(
    "This update is not the file that Boite signed. Nothing was replaced.",
    "Cette mise à jour n'est pas le fichier que Boite a signé. Rien n'a été remplacé.",
);
const OLDER: Text = Text(
    "This update holds {}, which is older than what runs. Nothing was replaced.",
    "Cette mise à jour contient {}, plus ancienne que celle qui tourne. Rien n'a été remplacé.",
);
const ANOTHER: Text = Text(
    "This update holds {}, not the version it announces. Nothing was replaced.",
    "Cette mise à jour contient {}, pas la version qu'elle annonce. Rien n'a été remplacé.",
);
const ODD: Text = Text("The release cannot be read: {}", "La version publiée est illisible\u{a0}: {}");
const FORBIDDEN: Text = Text(
    "Your organization does not allow this update, key updates.app in {}.",
    "Votre organisation n'autorise pas cette mise à jour, clé updates.app dans {}.",
);
const UNASKED: Text =
    Text("Nightly has to be chosen and confirmed first.", "Nightly doit d'abord être choisi et confirmé.");
const CORE: Text = Text(
    "The engine of Boite did not stop. Nothing was replaced.",
    "Le moteur de Boite ne s'est pas arrêté. Rien n'a été remplacé.",
);
const REFUSED: Text = Text(
    "The system did not give the right to install. Nothing was replaced.",
    "Le système n'a pas donné le droit d'installer. Rien n'a été remplacé.",
);
const UNFINISHED: Text = Text(
    "The installer of {} did not finish. This version is still the one that runs.",
    "L'installation de {} n'est pas allée au bout. C'est toujours cette version qui tourne.",
);
const PLACE: Text = Text("The update could not be installed: {}", "La mise à jour n'a pas pu être installée\u{a0}: {}");

impl Why {
    pub fn say(&self, words: &Words) -> String {
        match self {
            Self::Away(more) => words.fill(AWAY, more),
            Self::Silent => words.say(SILENT).into(),
            Self::Cut => words.say(CUT).into(),
            Self::Unsigned => words.say(UNSIGNED).into(),
            Self::Stranger => words.say(STRANGER).into(),
            Self::Altered => words.say(ALTERED).into(),
            Self::Older(version) => words.fill(OLDER, version),
            Self::Another(version) => words.fill(ANOTHER, version),
            Self::Odd(more) => words.fill(ODD, more),
            Self::Forbidden(file) => words.fill(FORBIDDEN, file),
            Self::Unasked => words.say(UNASKED).into(),
            Self::Core => words.say(CORE).into(),
            Self::Refused => words.say(REFUSED).into(),
            Self::Unfinished(version) => words.fill(UNFINISHED, version),
            Self::Place(more) => words.fill(PLACE, more),
        }
    }
}

/// As the core and the other machines hear it.
impl fmt::Display for Why {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.write_str(&self.say(Words::of("en")))
    }
}

impl From<std::io::Error> for Why {
    fn from(error: std::io::Error) -> Self {
        Self::Place(error.to_string())
    }
}
