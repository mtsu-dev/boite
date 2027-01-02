//! Why a core is not there, that of this computer or of another machine, and what the window says of it.

use crate::{texts::Text, words::Words};
use api::Time;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Away {
    #[default]
    Looking,
    Starting,
    /// It takes over the conversations of the Boite before it.
    Importing,
    /// It makes its journal smaller.
    Compacting,
    /// It runs and says nothing. `true` when this window started it, and may end it.
    Silent(bool),
    /// It could not start, for this reason.
    Failed(String),
    /// There is no program to start.
    Missing,
    /// Another machine, which does not answer.
    Off,
    /// The same, which turned this computer away.
    Refused,
    /// The same, whose Boite is too far from this one.
    Apart,
}

pub const RESTART: Text = Text("Force restart", "Forcer le redémarrage");
const LOOKING: Text = Text("Looking for Boite", "Recherche de Boite");
const STARTING: Text = Text("Starting Boite", "Démarrage de Boite");
const IMPORTING: Text = Text(
    "Bringing your conversations into the new version. This happens once and can take a few minutes.",
    "Reprise de vos conversations par la nouvelle version. Cela n'arrive qu'une fois et peut prendre quelques minutes.",
);
const COMPACTING: Text = Text(
    "Freeing disk space in the history. This happens once and can take a few minutes.",
    "Libération d'espace disque dans l'historique. Cela n'arrive qu'une fois et peut prendre quelques minutes.",
);
const SILENT: Text = Text("Boite on this computer stopped responding.", "Boite ne répond plus sur cet ordinateur.");
const FAILED: Text = Text(
    "The core on this computer did not start: {} Boite tries again by itself.",
    "Le cœur de cet ordinateur n'a pas démarré : {} Boite réessaie tout seul.",
);
const MISSING: Text = Text(
    "The core of Boite is not beside this program. Install Boite again.",
    "Le cœur de Boite n'est pas à côté de ce programme. Réinstallez Boite.",
);
pub const REACHING: Text = Text("Connecting to {}", "Connexion à {}");
pub const OFF: Text = Text("{} is offline", "{} est hors ligne");
const COPY: Text = Text("{} is offline: copy as of {time}", "{} est hors ligne : copie de {time}");
pub const REFUSED: Text = Text("{} no longer lets this computer in", "{} ne laisse plus entrer cet ordinateur");
pub const APART: Text = Text(
    "The versions of Boite on {} and here are too far apart. Update the older one.",
    "Les versions de Boite sur {} et ici sont trop éloignées. Mettez à jour la plus ancienne.",
);

impl Words {
    /// That the machine of this name is offline, and when it said what is shown of it.
    pub fn copied(&self, machine: &str, at: Time) -> String {
        self.fill(COPY, machine).replace("{time}", &self.moment(at))
    }
}

impl Away {
    /// What to say of the machine that has this name.
    pub fn say(&self, words: &Words, machine: &str) -> String {
        let text = match self {
            Self::Looking => LOOKING,
            Self::Starting => STARTING,
            Self::Importing => IMPORTING,
            Self::Compacting => COMPACTING,
            Self::Silent(_) => SILENT,
            Self::Missing => MISSING,
            Self::Off => return words.fill(OFF, machine),
            Self::Refused => return words.fill(REFUSED, machine),
            Self::Apart => return words.fill(APART, machine),
            Self::Failed(why) => {
                let why = words.kept(why);
                let ends = why.ends_with(['.', '!', '?']);
                return words.fill(FAILED, if ends { why } else { format!("{why}.") });
            }
        };
        words.say(text).into()
    }
}
