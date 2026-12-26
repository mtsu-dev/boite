//! What a step did, or does.

use crate::{wave::Kind, words::Words};
use api::steps::Deed;

impl Words {
    /// What a step did once it is over, and what it does until then.
    pub fn verb(&self, kind: Kind, deed: Option<Deed>, over: bool) -> &'static str {
        let usual = match kind {
            Kind::Think => {
                return self.tense(["Thought", "Thinking", "Réflexion", "Réfléchit"], over);
            }
            Kind::Wait => {
                return self.tense(["Asked you", "Waiting for you", "Vous a demandé", "Vous attend"], over);
            }
            Kind::Read => Deed::Read,
            Kind::Edit => Deed::Edit,
            Kind::Run => Deed::Other,
        };
        self.did(deed.unwrap_or(usual), over)
    }

    pub fn did(&self, deed: Deed, over: bool) -> &'static str {
        let forms = match deed {
            Deed::Command => ["Ran", "Running", "A exécuté", "Exécute"],
            Deed::Read => ["Read", "Reading", "A lu", "Lit"],
            Deed::Edit => ["Edited", "Editing", "A modifié", "Modifie"],
            Deed::Search => ["Searched", "Searching", "A cherché", "Cherche"],
            Deed::Web => ["Fetched", "Fetching", "A récupéré", "Récupère"],
            Deed::Agent => ["Delegated", "Delegating", "A délégué", "Délègue"],
            Deed::Other => ["Used", "Using", "A utilisé", "Utilise"],
        };
        self.tense(forms, over)
    }

    const fn tense(&self, [did, does, a_fait, fait]: [&'static str; 4], over: bool) -> &'static str {
        match (self.french, over) {
            (false, true) => did,
            (false, false) => does,
            (true, true) => a_fait,
            (true, false) => fait,
        }
    }
}
