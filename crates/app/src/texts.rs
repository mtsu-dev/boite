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
pub const NONE: Text = Text("None", "Aucun");
pub const MORE: Text = Text("More options", "Plus d’options");
pub const RESET: Text = Text("Reset", "Réinitialiser");
pub const CUSTOMIZE: Text = Text("Customize", "Personnaliser");
pub const FAILED: Text = Text("Failed", "Échec");
pub const NEEDS_YOU: Text = Text("Needs you", "Vous attend");
pub const PROJECT: Text = Text("Project", "Projet");
pub const QUESTION: Text = Text("Question", "Question");
pub const NEW_CONVERSATION: Text = Text("New conversation", "Nouvelle conversation");
pub const BACK: Text = Text("Back", "Précédent");
pub const RETURN: Text = Text("Back", "Retour");
pub const FORWARD: Text = Text("Forward", "Suivant");
/// Gives it to another app of a phone.
pub const SEND_TO: Text = Text("Share", "Partager");
pub const COPY: Text = Text("Copy", "Copier");
pub const STOP: Text = Text("Stop", "Arrêter");
pub const ANSWER: Text = Text("Answer", "Répondre");
pub const SKIP: Text = Text("Skip question", "Passer la question");
pub const ALLOW: Text = Text("Allow", "Autoriser");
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
/// One that is made wrong, that is too heavy, or of a kind that nothing here draws.
pub const UNSEEN: Text = Text("This picture cannot be shown here.", "Cette image ne peut pas être affichée ici.");
/// What a clean-up took away: see `api::messages::Gone`.
pub const GONE_PICTURE: Text = Text("Boite no longer keeps this picture", "Boite ne garde plus cette image");
pub const GONE_FILE: Text = Text("Boite no longer keeps this file", "Boite ne garde plus ce fichier");
pub const GONE_DETAILS: Text =
    Text("Boite no longer keeps the details of this step", "Boite ne garde plus le détail de cette étape");
pub const SHOW_IN_FOLDER: Text = Text("Show in folder", "Afficher dans le dossier");
pub const DOWNLOAD: Text = Text("Download", "Télécharger");
pub const ON: Text = Text("On {}", "Sur {}");
pub const OPEN_IT: Text = Text("Open {}", "Ouvrir {}");
pub const COPY_PATH: Text = Text("Copy path", "Copier le chemin");
pub const FIND_HERE: Text = Text("Find in this conversation", "Chercher dans cette conversation");
pub const FORK_HERE: Text = Text("Fork into a new conversation", "Bifurquer dans une nouvelle conversation");
pub const FORK_WORKTREE: Text = Text("Fork into a new worktree", "Bifurquer dans un nouveau worktree");
pub const NOT_NOW: Text = Text("Not now", "Pas maintenant");
pub const CANCEL: Text = Text("Cancel", "Annuler");
pub const DONE_ONES: Text = Text("Done", "Terminés");
pub const ARCHIVED_ONES: Text = Text("Archived", "Archivés");
pub const FILE: Text = Text("1 file", "1 fichier");
pub const FILTERS: Text = Text("Filter", "Filtrer");
pub const FILES: Text = Text("{} files", "{} fichiers");
pub const SHOW_STEPS: Text = Text("Show the steps", "Voir les étapes");
pub const WORKING_WORD: Text = Text("Working", "En cours");
pub const MENTION: Text = Text("Mention a file", "Mentionner un fichier");
pub const COMMANDS: Text = Text("Commands", "Commandes");
pub const TAKE_OUT: Text = Text("Remove", "Retirer");
pub const PERMISSION: Text = Text("Permission", "Permission");
pub const OPEN: Text = Text("Open", "Ouvrir");
pub const CLOSE: Text = Text("Close", "Fermer");
pub const CLOSE_NAMED: Text = Text("Close {}", "Fermer {}");
pub const UNTITLED: Text = Text("Untitled conversation", "Conversation sans titre");
pub const FOLD_QUESTION: Text = Text("Fold the question", "Replier la question");
pub const UNFOLD_QUESTION: Text = Text("Open the question", "Déplier la question");
pub const PREVIOUS_QUESTION: Text = Text("Previous question", "Question précédente");
pub const NEXT_QUESTION: Text = Text("Next question", "Question suivante");
pub const VIEW: Text = Text("View", "Vue");
pub const ZOOM_IN: Text = Text("Zoom in", "Agrandir");
pub const ZOOM_OUT: Text = Text("Zoom out", "Réduire");
pub const ATTACH_MORE: Text = Text("Show {} more", "Afficher {} de plus");
pub const OTHER_ONE: Text = Text("Another conversation", "Une autre conversation");
pub const RECEIVED: Text = Text("Received from", "Reçu de");
pub const CREW_OF: Text = Text("Subagents", "Sous-agents");
pub const TASKS: Text = Text("Goal and todos", "Objectif et tâches");
pub const COUNCIL: Text = Text("Council", "Conseil");
pub const PLAIN_LINK: Text = Text(
    "Credentials only travel over an encrypted connection or inside a private network (this computer, its local address, Tailscale or HTTPS).",
    "Les identifiants ne passent que par une connexion chiffrée ou un réseau privé (cet ordinateur, son adresse locale, Tailscale ou HTTPS).",
);
pub const PRIVATE_LINK: Text = Text(
    "This connection is not encrypted: someone on your network could read these credentials.",
    "Cette connexion n'est pas chiffrée\u{a0}: quelqu'un sur votre réseau pourrait lire ces identifiants.",
);
pub const STOP_CREW: Text = Text("Stop subagents", "Arrêter les sous-agents");
pub const STOP_CREW_HINT: Text = Text(
    "Stops the work this conversation sent and waits on. The agent itself is not stopped.",
    "Arrête le travail que cette conversation a lancé et attend. L'agent lui-même continue.",
);
pub const PAUSE: Text = Text("Pause", "Mettre en pause");
pub const PAUSED: Text = Text("Paused", "En pause");
pub const MADE_HERE: Text = Text("Changed in this conversation", "Modifiés dans cette conversation");
pub const RUNNING: Text = Text("running", "en cours");
pub const CONNECT_PROVIDER: Text = Text("Connect a provider", "Connecter un fournisseur");
pub const WATCHES: Text = Text("Pull request watches", "PR surveillées");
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
pub const MEGA: Text = Text("{} MB", "{} Mo");
pub const MEMORY: Text = Text("Memory", "Mémoire");
pub const MEMORY_FAILED: Text = Text("Memory update failed", "Échec de la mise à jour de la mémoire");
pub const WEIGHS: Text = Text("memory {}", "mémoire {}");
pub const CONNECTORS: Text = Text("Connectors", "Connecteurs");
pub const CANCEL_MOVE: Text = Text("Cancel move", "Annuler le déplacement");
pub const MOVE_LATER: Text = Text("Move after this turn", "Déplacer après ce tour");
pub const OPEN_LIST: Text = Text("Open list", "Liste de suivi");
pub const REMOVE: Text = Text("Remove", "Supprimer");
pub const ROUTINES: Text = Text("Routines", "Routines");
pub const EDIT: Text = Text("Edit", "Modifier");
pub const SEND: Text = Text("Send", "Envoyer");
pub const OFF: Text = Text("Off", "Désactivée");
pub const SWITCHED_ON: Text = Text("On", "Activé");
pub const SWITCHED_OFF: Text = Text("Off", "Désactivé");
pub const REFUSE: Text = Text("Refuse", "Refuser");
pub const DISMISS: Text = Text("Dismiss", "Ignorer");
pub const CREATE: Text = Text("Create", "Créer");
pub const SAVE: Text = Text("Save", "Enregistrer");
pub const BLOCK: Text = Text("Block", "Bloc");
pub const OF_ALL: Text = Text("{} of {all}", "{} sur {all}");
pub const CHOOSE: Text = Text("Choose", "Choisir");
pub const COMES: Text = Text("Downloading {}", "Téléchargement de {}");
pub const DOWNLOADING: Text = Text("Downloading", "Téléchargement");
pub const DURATION: Text = Text("Duration", "Durée");
pub const APPLY: Text = Text("Apply", "Appliquer");
pub const SYSTEM: Text = Text("System", "Système");
pub const REMOTE_ACCESS: Text = Text("Remote access", "Accès à distance");
pub const FOLDER_HERE: Text = Text("Folder on this machine", "Dossier sur cette machine");
pub const EXPORT: Text = Text("Export", "Exporter");
pub const INSTALL: Text = Text("Install", "Installer");
pub const SIGN_IN_PAGE: Text = Text("Open the sign-in page", "Ouvrir la page de connexion");
pub const CONNECT: Text = Text("Connect", "Connecter");
pub const RECOMMENDED: Text = Text("Recommended", "Recommandé");
pub const TOKENS: Text = Text("tokens", "jetons");
pub const DISCONNECT: Text = Text("Disconnect", "Déconnecter");
pub const RECONNECT: Text = Text("Reconnect", "Reconnecter");
pub const TOGGLE: Text = Text("Enable or disable {}", "Activer ou désactiver {}");
pub const TEST: Text = Text("Test", "Tester");
pub const ASLEEP: Text = Text(
    "No routine or event wakes it. Your messages still run.",
    "Aucune routine ni aucun événement ne le réveille. Vos messages passent toujours.",
);
pub const ACTIONS_OF: Text = Text("Actions of {}", "Actions de {}");
pub const AGENTS: Text = Text("Agents", "Agents");
pub const SHOW_ALL: Text = Text("Show all", "Tout afficher");
pub const LINK_FROM: Text = Text("Link from another machine", "Lien d'une autre machine");
#[cfg(any(target_os = "linux", target_os = "macos", afar))]
pub const PASTE: Text = Text("Paste", "Coller");
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub const CUT: Text = Text("Cut", "Couper");
pub const ALL_PROJECTS: Text = Text("All projects", "Tous les projets");
pub const ALL_MACHINES: Text = Text("All machines", "Toutes les machines");
pub const MACHINE: Text = Text("Machine", "Machine");
pub const ARCHIVED: Text = Text("Archived", "Archivé");
pub const HIDE: Text = Text("Hide", "Masquer");
pub const HIDE_BUTTON: Text = Text("Hide this button", "Masquer ce bouton");
pub const HISTORY: Text = Text("History", "Historique");
pub const UNDO: Text = Text("Undo", "Annuler");
pub const ERROR: Text = Text("Error", "Erreur");
pub const OPEN_CONVERSATION: Text = Text("Open conversation", "Ouvrir la conversation");
pub const INSTALL_IT: Text = Text("Install {}", "Installer {}");
pub const LOOKS: Text = Text("Checking for updates", "Recherche de mises à jour");
pub const PREVIEW: Text = Text("Preview", "Aperçu");
pub const RESTART: Text = Text("Restart", "Redémarrer");
pub const SOURCE: Text = Text("Source", "Source");
pub const CONNECTED: Text = Text("Connected", "Connecté");
pub const PERSONAL: Text = Text("Personal account", "Compte personnel");
pub const ACCOUNTS: Text = Text("{} accounts", "{} comptes");
pub const SOME_LEFT: Text = Text("{} left", "{} restants");
pub const DATE: Text = Text("Date and time", "Date et heure");
pub const DELETE: Text = Text("Delete", "Supprimer");
pub const DEFAULT: Text = Text("Default", "Par défaut");
pub const BROWSER: Text = Text("Browser", "Navigateur");
pub const RELOAD: Text = Text("Reload", "Recharger");
pub const OPEN_OUTSIDE: Text = Text("Open in the system browser", "Ouvrir dans le navigateur du système");
pub const UNTITLED_PAGE: Text = Text("Untitled page", "Page sans titre");
pub const PRIVATE: Text = Text("Private", "Privé");
pub const SHOW_MORE: Text = Text("Show {} more", "Voir {} de plus");
pub const STATUS: Text = Text("Status", "État");
pub const YOU: Text = Text("You", "Vous");

pub const RETRY: Text = Text("Retry", "Réessayer");
pub const UPDATE: Text = Text("Update", "Mettre à jour");
pub const CHECK_AGAIN: Text = Text("Check again", "Vérifier à nouveau");
pub const STARTING: Text = Text("Starting", "Démarrage");
pub const PICTURE: Text = Text("Live view of {}", "Vue en direct de {}");
pub const TURNS: Text = Text("Rotate", "Pivoter");
pub const SAVED_IN: Text = Text("Saved in {}", "Enregistré dans {}");
pub const REFRESH: Text = Text("Refresh", "Actualiser");
pub const ADVANCED_SETTINGS: Text = Text("Advanced settings", "Réglages avancés");
pub const PROVIDER: Text = Text("Provider", "Fournisseur");
pub const CHANGES: Text = Text("Changes", "Modifications");
pub const REOPEN: Text = Text("Reopen", "Rouvrir");
pub const MIC_WAITS: Text = Text("Waiting for microphone", "Attente du micro");
pub const THINKING: Text = Text("Thinking", "Réflexion");
pub const SIGN_IN_AGAIN: Text = Text("Sign in again", "Se reconnecter");
pub const TURNED_OFF: Text = Text("Turned off", "Désactivé");
pub const INPUT: Text = Text("Input", "Entrée");
pub const OUTPUT: Text = Text("Output", "Sortie");
pub const ACTIVE: Text = Text("Active", "Actif");

/// Something that waits, to be read before it is answered.
pub const SEE: Text = Text("Review", "Voir");
pub const ENTER: Text = Text("Join", "Rejoindre");
pub const DETAILS: Text = Text("Details", "Détails");
pub const CLEAR: Text = Text("Clear", "Effacer");
pub const TASK: Text = Text("Task", "Tâche");
pub const RESULT: Text = Text("Result", "Résultat");
pub const DECLINE: Text = Text("Decline", "Refuser");
/// What is at work, or the turn of a mochi when nothing says more.
pub const WORKS: Text = Text("Working", "Au travail");
pub const EDIT_ONE: Text = Text("Edit {}", "Modifier {}");
/// For good, where [`REMOVE_IT`] takes it off a list.
pub const REMOVE_ONE: Text = Text("Remove {}", "Supprimer {}");
pub const WORK_DETAILS: Text = Text("Work details", "Suivi");
pub const RAW_AUDIO: Text = Text("Raw audio", "Audio brut");
/// What an agent chose and nobody asked for.
pub const UNASKED: Text = Text("Choices you didn't ask for", "Choix que vous n'avez pas demandés");
pub const NEW: Text = Text("New", "Nouveau");
pub const UNAVAILABLE: Text = Text("Unavailable", "Indisponible");
pub const UNTIL_RESTORED: Text = Text("Archived until restored", "Archivés jusqu’à restauration");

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
            if path.extension().is_none_or(|kind| kind != "rs") {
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
