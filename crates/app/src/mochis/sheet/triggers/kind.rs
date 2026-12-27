//! Where the event of a trigger comes from: its name, its sign, and what it is good for.

use crate::{texts::Text, theme::icon};
use api::triggers::Source;

/// Where an event comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Webhook,
    File,
    Pr,
    Mail,
    Incidents,
}

impl Kind {
    pub const fn of(source: &Source) -> Self {
        match source {
            Source::Webhook => Self::Webhook,
            Source::File { .. } => Self::File,
            Source::Pr { .. } => Self::Pr,
            Source::Mail { .. } => Self::Mail,
            Source::Incidents { .. } => Self::Incidents,
        }
    }

    pub const fn name(self) -> Text {
        match self {
            Self::Webhook => Text("Webhook", "Webhook"),
            Self::File => Text("Project files", "Fichiers du projet"),
            Self::Pr => Text("Pull requests", "Pull requests"),
            Self::Mail => Text("Mail", "Mail"),
            Self::Incidents => crate::incidents::INCIDENTS,
        }
    }

    pub const fn sign(self) -> char {
        match self {
            Self::Webhook => icon::WEBHOOK,
            Self::File => icon::FILE,
            Self::Pr => icon::PULL_OPEN,
            Self::Mail => icon::MAIL,
            Self::Incidents => icon::ALERT,
        }
    }

    /// Whether it happens in a project.
    pub const fn is_placed(self) -> bool {
        matches!(self, Self::File | Self::Pr | Self::Incidents)
    }

    /// What wakes the mochi, and an example of what it may do then.
    pub const fn says(self) -> [Text; 2] {
        match self {
            Self::Webhook => [
                Text(
                    "Another app or service calls its web address to wake the mochi.",
                    "Une autre appli ou un service appelle son adresse web pour réveiller le mochi.",
                ),
                Text(
                    "For example: read the deploy report and tell me if anything failed.",
                    "Par exemple\u{a0}: lis le rapport de déploiement et dis-moi si quelque chose a échoué.",
                ),
            ],
            Self::File => [
                Text(
                    "The mochi wakes when files change in the project picked.",
                    "Le mochi se réveille quand des fichiers changent dans le projet choisi.",
                ),
                Text(
                    "For example: check the changed files and list what could break the build.",
                    "Par exemple\u{a0}: vérifie les fichiers modifiés et liste ce qui pourrait casser la compilation.",
                ),
            ],
            Self::Pr => [
                Text(
                    "The mochi wakes when something happens to a pull request of the project picked: failed checks, a review, a merge.",
                    "Le mochi se réveille quand il se passe quelque chose sur une pull request du projet choisi\u{a0}: vérifications en échec, revue, fusion.",
                ),
                Text(
                    "For example: look at the pull request and sum up what needs my attention.",
                    "Par exemple\u{a0}: regarde la pull request et résume ce qui demande mon attention.",
                ),
            ],
            Self::Mail => [
                Text(
                    "The mochi wakes when a new mail comes into your Gmail inbox. It only reads.",
                    "Le mochi se réveille quand un nouveau mail arrive dans votre boîte Gmail. Il ne fait que lire.",
                ),
                Text(
                    "For example: tell me which mails need an answer today, one line each.",
                    "Par exemple\u{a0}: dis-moi quels mails demandent une réponse aujourd'hui, une ligne chacun.",
                ),
            ],
            Self::Incidents => [
                Text(
                    "Wake this mochi when someone reports or updates an incident in a project it can access.",
                    "Réveiller ce mochi dès qu'un incident est signalé ou mis à jour dans un projet auquel il a accès.",
                ),
                Text(
                    "Check the incident and explain how you fixed it.",
                    "Vérifie l'incident et explique comment tu l'as résolu.",
                ),
            ],
        }
    }
}
