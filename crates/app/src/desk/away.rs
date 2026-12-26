//! Why the core of this computer is not there, and what the window says of it.

use crate::{texts::Text, words::Words};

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

impl Away {
    pub fn say(&self, words: &Words) -> String {
        let text = match self {
            Self::Looking => LOOKING,
            Self::Starting => STARTING,
            Self::Importing => IMPORTING,
            Self::Compacting => COMPACTING,
            Self::Silent(_) => SILENT,
            Self::Missing => MISSING,
            Self::Failed(why) => {
                let ends = why.ends_with(['.', '!', '?']);
                return words.fill(FAILED, if ends { why.clone() } else { format!("{why}.") });
            }
        };
        words.say(text).into()
    }
}
