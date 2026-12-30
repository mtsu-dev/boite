//! The commands of the window, by the names of `keybindings.json`: what each is called, its keys, and those a person
//! chose in their place.

mod chord;
mod table;

pub use chord::{Chord, Reserved, held, here, own};
pub use table::{Bound, Chords, Place, entry, meet};

use crate::{texts::Text, theme::icon, words::Words};

/// The one command that the wheel runs, and no key.
pub const WHEEL: &str = "zoom-wheel";

pub struct Command {
    pub id: &'static str,
    pub name: Text,
    key: &'static str,
    pub mark: char,
    /// It is about the conversation on screen.
    pub here: bool,
}

/// Each on a line: its name, its keys, its icon, what it is called, and whether it is about the conversation on screen.
macro_rules! commands {
    ($all:ident $($id:literal $key:literal $mark:ident $english:literal $french:literal $here:literal;)*) => {
        pub const $all: &[Command] = &[$(Command {
            id: $id, name: Text($english, $french), key: $key, mark: icon::$mark, here: $here,
        }),*];
    };
}

commands! { ALL
    "new-thread" "mod+n" PLUS "New conversation" "Nouvelle conversation" false;
    "palette" "mod+k" SEARCH "Search" "Rechercher" false;
    "add-project" "" FOLDER_PLUS "Add a project" "Ajouter un projet" false;
    "import-session" "" DOWNLOAD "Import a session" "Importer une session" false;
    "pair" "" PHONE "Add a device" "Ajouter un appareil" false;
    "sidebar" "mod+s" PANEL_CLOSE "Show or hide the sidebar" "Afficher ou masquer la barre latérale" false;
    "settings" "mod+comma" GEAR "Open settings" "Ouvrir les réglages" false;
    "appearance" "" PALETTE "Appearance settings" "Réglages d'apparence" false;
    "tour" "" BOOK "Show the tour again" "Revoir la prise en main" false;
    "providers" "" PLUG "Providers and accounts" "Fournisseurs et comptes" false;
    "theme-dark" "" PALETTE "Dark theme" "Thème sombre" false;
    "theme-light" "" PALETTE "Light theme" "Thème clair" false;
    "theme-system" "" PALETTE "System theme" "Thème du système" false;
    "panel" "mod+alt+b" SIDE_OPEN "Show or hide the panel" "Afficher ou masquer le panneau" true;
    "changes" "mod+shift+c" DIFF "Changes" "Modifications" true;
    "files" "mod+shift+f" FOLDER "Files" "Fichiers" true;
    "browser" "mod+shift+j" GLOBE "Browser" "Navigateur" true;
    "tasks" "mod+shift+k" LIST_CHECKS "Goal and todos" "Objectif et tâches" true;
    "trace" "" CPU "Processes" "Processus" true;
    "terminal" "mod+j" TERMINAL "Show or hide the terminal" "Afficher ou masquer le terminal" true;
    "close-surface" "mod+w" CLOSE "Close the active surface" "Fermer la surface active" true;
    "pin" "" PIN "Pin or unpin this conversation" "Épingler ou désépingler cette conversation" true;
    "find" "mod+f" SEARCH "Find in this conversation" "Chercher dans cette conversation" true;
    "rename" "f2" PENCIL "Rename this conversation" "Renommer cette conversation" true;
    "retitle" "" PENCIL "Have the agent rename it" "Renommer avec l'agent" true;
    "archive" "" ARCHIVE "Archive this conversation" "Archiver cette conversation" true;
    "copy-answer" "mod+alt+c" COPY "Copy the last answer" "Copier la dernière réponse" true;
    "reopen-thread" "mod+shift+t" AGAIN "Reopen the conversation archived last" "Rouvrir la dernière conversation archivée" false;
    "send-and-draft" "mod+enter" ARROW_UP "Send, then begin another conversation" "Envoyer, puis commencer une autre conversation" false;
    "stash" "mod+shift+s" INBOX "Put the message aside, or take it back" "Mettre le message de côté, ou le reprendre" false;
    "composer-model" "mod+shift+m" SPARKLES "Choose the model" "Choisir le modèle" false;
    "composer-effort" "" ZAP "Choose the effort" "Choisir l'effort" false;
    "composer-mode" "" HAND "Choose the permissions" "Choisir les permissions" false;
    "composer-attach" "" PAPERCLIP "Attach files" "Joindre des fichiers" false;
    "focus-composer" "mod+l" PENCIL "Go to the message box" "Aller au champ de message" false;
    "region-next" "f6" ARROW_RIGHT "Next area of the window" "Zone suivante de la fenêtre" false;
    "region-previous" "shift+f6" ARROW_LEFT "Previous area of the window" "Zone précédente de la fenêtre" false;
    "thread-previous" "alt+up" ARROW_UP "Previous conversation" "Conversation précédente" false;
    "thread-next" "alt+down" ARROW_DOWN "Next conversation" "Conversation suivante" false;
    "waiting-previous" "alt+shift+up" ARROW_UP "Previous conversation that needs you" "Conversation précédente qui vous attend" false;
    "waiting-next" "alt+shift+down" ARROW_DOWN "Next conversation that needs you" "Conversation suivante qui vous attend" false;
    "project-previous" "mod+alt+pageup" ARROW_UP "Previous project" "Projet précédent" false;
    "project-next" "mod+alt+pagedown" ARROW_DOWN "Next project" "Projet suivant" false;
    "zoom-wheel" "" ZOOM_IN "Interface size with the wheel" "Taille de l'interface à la molette" false;
    "thread-1" "alt+1" ARROW_RIGHT "First conversation of the list" "Première conversation de la liste" false;
}

// Those that take no keys: a person finds them by their names.
commands! { KEYLESS
    "export-thread" "" DOWNLOAD "Export this conversation" "Exporter cette conversation" true;
    "subagents" "" BOT "Show the subagents" "Afficher les sous-agents" true;
    "keyboard" "" KEYBOARD "Keyboard shortcuts" "Raccourcis clavier" false;
    "task-manager" "" CPU "Task manager" "Gestionnaire des tâches" false;
    "archived" "" ARCHIVE "Archived conversations" "Conversations archivées" false;
}

// The commands of a terminal, whose keys count only while it has the keyboard.
commands! { SHELL
    "terminal-new" "mod+n" PLUS "New terminal" "Nouveau terminal" true;
    "terminal-split" "mod+d" COLUMNS "Split the terminal right" "Diviser le terminal à droite" true;
    "terminal-split-vertical" "mod+shift+d" ROWS "Split the terminal down" "Diviser le terminal en bas" true;
    "terminal-close" "mod+w" CLOSE "Close the terminal" "Fermer le terminal" true;
    "terminal-find" "mod+shift+f" SEARCH "Find in the terminal" "Chercher dans le terminal" true;
    "terminal-history" "mod+shift+h" HISTORY "Recent commands of the shell" "Commandes récentes du shell" true;
    "terminal-previous-command" "mod+up" ARROW_UP "Scroll to the previous prompt" "Remonter à l'invite précédente" true;
    "terminal-next-command" "mod+down" ARROW_DOWN "Scroll to the next prompt" "Descendre à l'invite suivante" true;
    "terminal-next-tab" "mod+pagedown" ARROW_RIGHT "Next terminal tab" "Onglet de terminal suivant" true;
    "terminal-previous-tab" "mod+pageup" ARROW_LEFT "Previous terminal tab" "Onglet de terminal précédent" true;
}

const NTH: Text = Text("Go to conversation {}", "Aller à la conversation {}");

/// What a command is called, for one that the window has.
pub fn title(words: &Words, id: &str) -> Option<String> {
    if let Some(nth) = id.strip_prefix("thread-").filter(|nth| nth.parse::<u8>().is_ok()) {
        return Some(words.fill(NTH, nth));
    }
    let known = ALL.iter().chain(SHELL).find(|command| command.id == id)?;
    Some(words.say(known.name).into())
}
