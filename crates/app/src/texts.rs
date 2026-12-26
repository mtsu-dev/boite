//! What the window says, in its two languages and in the words of `packages/ui/src/lib/strings`. A text stands beside
//! the only place that says it; those that several places say are here. What has a count, a time or a grammar is said by
//! `phrases.rs`.

use crate::words::Words;

/// The same text in English and in French.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text(pub &'static str, pub &'static str);

impl Words {
    pub const fn say(&self, text: Text) -> &'static str {
        if self.french { text.1 } else { text.0 }
    }

    /// The same with a name or a number in the place of its `{}`.
    pub fn fill(&self, text: Text, with: impl ToString) -> String {
        self.say(text).replace("{}", &with.to_string())
    }
}

pub const ACTIVITY: Text = Text("Activity", "Activité");
pub const SETTINGS: Text = Text("Settings", "Réglages");
pub const LEFT: Text = Text("{}% left", "{}\u{a0}% restants");

pub const DONE: Text = Text("Done", "Terminé");
pub const FAILED: Text = Text("Failed", "Échec");
pub const NEEDS_YOU: Text = Text("Needs you", "Vous attend");
pub const PROJECT: Text = Text("Project", "Projet");
pub const QUESTION: Text = Text("Question", "Question");
pub const NEW_CONVERSATION: Text = Text("New conversation", "Nouvelle conversation");
pub const BACK: Text = Text("Back", "Précédent");
pub const RETURN: Text = Text("Back", "Retour");
pub const FORWARD: Text = Text("Forward", "Suivant");
pub const COPY: Text = Text("Copy", "Copier");
pub const STOP: Text = Text("Stop", "Arrêter");
pub const ANSWER: Text = Text("Answer", "Répondre");
pub const SKIP: Text = Text("Skip question", "Passer la question");
pub const ALLOW_ONCE: Text = Text("Allow once", "Autoriser une fois");
pub const ALWAYS_ALLOW: Text = Text("Always allow", "Toujours autoriser");
pub const DENY: Text = Text("Deny", "Refuser");
pub const DENIED: Text = Text("Denied", "Refusé");
pub const EFFORT: Text = Text("Effort", "Effort");
pub const MODEL: Text = Text("Model", "Modèle");
pub const STOPPED: Text = Text("Stopped", "S'est arrêté");
pub const RESUME: Text = Text("Resume", "Reprendre");
pub const DISPLAY: Text = Text("Display options", "Options d'affichage");
pub const PROJECTS: Text = Text("Projects", "Projets");
pub const RECENT: Text = Text("Recent", "Récents");
pub const ADD_PROJECT: Text = Text("Add a project", "Ajouter un projet");
pub const RENAME: Text = Text("Rename", "Renommer");
pub const MARK_DONE: Text = Text("Mark done", "Marquer comme terminée");
pub const ARCHIVE: Text = Text("Archive", "Archiver");
pub const RESTORE: Text = Text("Restore", "Restaurer");
pub const SHOW: Text = Text("Show", "Afficher");
pub const COPY_LINK: Text = Text("Copy link", "Copier le lien");
pub const SHOW_IN_FOLDER: Text = Text("Show in folder", "Afficher dans le dossier");
pub const DOWNLOAD: Text = Text("Download", "Télécharger");
pub const OPEN_IT: Text = Text("Open {}", "Ouvrir {}");
pub const COPY_PATH: Text = Text("Copy path", "Copier le chemin");
pub const FIND_HERE: Text = Text("Find in this conversation", "Chercher dans cette conversation");
pub const FORK_HERE: Text = Text("Fork into a new conversation", "Bifurquer dans une nouvelle conversation");
pub const NOT_NOW: Text = Text("Not now", "Pas maintenant");
pub const CANCEL: Text = Text("Cancel", "Annuler");
pub const DONE_ONES: Text = Text("Done", "Terminés");
pub const ARCHIVED_ONES: Text = Text("Archived", "Archivés");
pub const WORKING_WORD: Text = Text("Working", "En cours");
pub const MENTION: Text = Text("Mention a file", "Mentionner un fichier");
pub const COMMANDS: Text = Text("Commands", "Commandes");
pub const TAKE_OUT: Text = Text("Remove", "Retirer");
pub const PERMISSION: Text = Text("Permission", "Permission");
pub const OPEN: Text = Text("Open", "Ouvrir");
pub const CLOSE: Text = Text("Close", "Fermer");
pub const CLOSE_NAMED: Text = Text("Close {}", "Fermer {}");
pub const VIEW: Text = Text("View", "Vue");
pub const ZOOM_IN: Text = Text("Zoom in", "Agrandir");
pub const ZOOM_OUT: Text = Text("Zoom out", "Réduire");
pub const RECEIVED: Text = Text("Received from", "Reçu de");
pub const CREW_OF: Text = Text("Subagents", "Sous-agents");
pub const TASKS: Text = Text("Goal and tasks", "Objectif et tâches");
pub const COUNCIL: Text = Text("Council", "Conseil");
pub const AT_WORK: Text = Text("At work", "En cours");
pub const NO_LONGER: Text = Text("No longer running", "Plus en cours");
pub const PAUSE: Text = Text("Pause", "Mettre en pause");
pub const PAUSED: Text = Text("Paused", "En pause");
pub const MADE_HERE: Text = Text("Changed in this conversation", "Modifiés dans cette conversation");
pub const RUNNING: Text = Text("running", "en cours");
pub const CONNECT_PROVIDER: Text = Text("Connect a provider", "Connecter un fournisseur");
pub const NAME: Text = Text("Name", "Nom");
pub const ADD: Text = Text("Add", "Ajouter");
pub const COMMAND: Text = Text("Command", "Commande");
pub const ARGS: Text = Text("Arguments", "Arguments");
pub const ARGS_HINT: Text = Text("One argument per line.", "Un argument par ligne.");
pub const ADD_VARIABLE: Text = Text("Add variable", "Ajouter une variable");
pub const VALUE: Text = Text("Value", "Valeur");
pub const FILL_IN: Text = Text("Fill in {}.", "Renseignez le champ {}.");
pub const REMOVE_IT: Text = Text("Remove {}", "Retirer {}");
pub const SETTINGS_OF: Text = Text("{}'s settings", "Réglages de {}");
pub const MEMORY: Text = Text("Memory", "Mémoire");
pub const OPEN_LIST: Text = Text("Open list", "Liste de suivi");
pub const REMOVE: Text = Text("Remove", "Supprimer");
pub const ROUTINES: Text = Text("Routines", "Routines");
pub const EDIT: Text = Text("Edit", "Modifier");
pub const SEND: Text = Text("Send", "Envoyer");
pub const SAVE: Text = Text("Save", "Enregistrer");
pub const INSTALL: Text = Text("Install", "Installer");
pub const SIGN_IN_PAGE: Text = Text("Open the sign-in page", "Ouvrir la page de connexion");
pub const CONNECT: Text = Text("Connect", "Connecter");
pub const ASLEEP: Text = Text(
    "No routine or event wakes it. Your messages still run.",
    "Aucune routine ni aucun événement ne le réveille. Vos messages passent toujours.",
);
pub const ACTIONS_OF: Text = Text("Actions of {}", "Actions de {}");
pub const ALL_PROJECTS: Text = Text("All projects", "Tous les projets");
pub const ARCHIVED: Text = Text("Archived", "Archivé");
pub const HIDE: Text = Text("Hide", "Masquer");
pub const HISTORY: Text = Text("History", "Historique");
pub const UNDO: Text = Text("Undo", "Annuler");
pub const ERROR: Text = Text("Error", "Erreur");
pub const OPEN_CONVERSATION: Text = Text("Open conversation", "Ouvrir la conversation");
pub const INSTALL_IT: Text = Text("Install {}", "Installer {}");
pub const CONNECTED: Text = Text("Connected", "Connecté");
pub const PERSONAL: Text = Text("Personal account", "Compte personnel");
pub const ACCOUNTS: Text = Text("{} accounts", "{} comptes");
pub const SOME_LEFT: Text = Text("{} left", "{} restants");
pub const DATE: Text = Text("Date and time", "Date et heure");
pub const DELETE: Text = Text("Delete", "Supprimer");
pub const DEFAULT: Text = Text("Default", "Par défaut");
pub const BROWSER: Text = Text("Browser", "Navigateur");
pub const SHOW_MORE: Text = Text("Show {} more", "Voir {} de plus");
pub const STATUS: Text = Text("Status", "État");
pub const YOU: Text = Text("You", "Vous");

pub const RETRY: Text = Text("Retry", "Réessayer");
pub const CHECK_AGAIN: Text = Text("Check again", "Vérifier à nouveau");
pub const REFRESH: Text = Text("Refresh", "Actualiser");
pub const PROVIDER: Text = Text("Provider", "Fournisseur");
pub const CHANGES: Text = Text("Changes", "Modifications");
pub const REOPEN: Text = Text("Reopen", "Rouvrir");
pub const MIC_WAITS: Text = Text("Waiting for microphone", "Attente du micro");
pub const THINKING: Text = Text("Thinking", "Réflexion");
pub const SIGN_IN_AGAIN: Text = Text("Sign in again", "Se reconnecter");
pub const TURNED_OFF: Text = Text("Turned off", "Désactivé");
pub const INPUT: Text = Text("Input", "Entrée");
pub const OUTPUT: Text = Text("Output", "Sortie");

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, fs, path::Path};

    /// What a literal at the start of a source says, and the source after it.
    fn literal(source: &str) -> Option<(&str, &str)> {
        let inside = source.trim_start().strip_prefix('"')?;
        let mut escaped = false;
        let end = inside.find(|sign| {
            let ends = sign == '"' && !escaped;
            escaped = sign == '\\' && !escaped;
            ends
        })?;
        Some((&inside[..end], &inside[end + 1..]))
    }

    /// Goes through the texts of a folder, with the name of each that has one.
    fn read(folder: &Path, told: &mut impl FnMut(&str, (&str, &str))) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                read(&path, told);
                continue;
            }
            let source = fs::read_to_string(&path).unwrap();
            for (at, start) in source.match_indices("Text(") {
                let Some((english, rest)) = literal(&source[at + start.len()..]) else { continue };
                let Some((french, _)) = rest.strip_prefix(',').and_then(literal) else { continue };
                let line = source[..at].rsplit('\n').next().unwrap();
                let name = line.strip_suffix(": Text = ").and_then(|line| line.rsplit(' ').next());
                told(name.unwrap_or_default(), (english, french));
            }
        }
    }

    #[test]
    fn no_text_is_empty_and_none_has_two_names() {
        let (mut count, mut names) = (0, HashMap::<(String, String), String>::new());
        read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut |name, (english, french)| {
            count += 1;
            assert!(!english.is_empty() && !french.is_empty(), "{name} says {english:?} and {french:?}");
            if !name.is_empty()
                && let Some(other) = names.insert((english.into(), french.into()), name.into())
            {
                panic!("{other} and {name} both say {english:?}");
            }
        });
        assert!(count > 500, "only {count} texts were read");
    }
}
