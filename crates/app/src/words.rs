//! What the window says, in the words of `packages/ui/src/lib/strings`.

use api::threads::{PermissionMode, Phase};
use chrono::{DateTime, Datelike, Days, Local};

pub struct Words {
    french: bool,
    pub done: &'static str,
    pub failed: &'static str,
    pub needs_you: &'static str,
    pub now: &'static str,
    pub new_conversation: &'static str,
    pub back: &'static str,
    pub forward: &'static str,
    pub sidebar: &'static str,
    pub start_in: &'static str,
    pub on: &'static str,
    pub in_folder: &'static str,
    pub no_project: &'static str,
    pub looking: &'static str,
    pub jump: &'static str,
    pub copy: &'static str,
    pub send: &'static str,
    pub stop: &'static str,
    pub answer: &'static str,
    pub skip: &'static str,
    pub type_answer: &'static str,
    pub or_type_answer: &'static str,
    pub waiting_approval: &'static str,
    pub allow_once: &'static str,
    pub always_allow: &'static str,
    pub deny: &'static str,
    pub denied: &'static str,
    pub error_title: &'static str,
    pub input: &'static str,
    pub output: &'static str,
    pub show_all: &'static str,
    pub thinking: &'static str,
    pub dismiss: &'static str,
    pub effort: &'static str,
    pub model: &'static str,
    pub permissions: &'static str,
    pub default: &'static str,
    pub compacted: &'static str,
}

static ENGLISH: Words = Words {
    french: false,
    done: "Done",
    failed: "Failed",
    needs_you: "Needs you",
    now: "now",
    new_conversation: "New conversation",
    back: "Back",
    forward: "Forward",
    sidebar: "Toggle the sidebar",
    start_in: "Start a conversation in",
    on: "on",
    in_folder: "in",
    no_project: "No project yet",
    looking: "Looking for Boite",
    jump: "Jump to newest",
    copy: "Copy",
    send: "Send",
    stop: "Stop",
    answer: "Answer",
    skip: "Skip question",
    type_answer: "Type your answer",
    or_type_answer: "Or type your own answer",
    waiting_approval: "Waiting for approval",
    allow_once: "Allow once",
    always_allow: "Always allow",
    deny: "Deny",
    denied: "Denied",
    error_title: "The agent couldn't continue",
    input: "Input",
    output: "Output",
    show_all: "Show all",
    thinking: "Thinking",
    dismiss: "Dismiss",
    effort: "Effort",
    model: "Model",
    permissions: "Permissions",
    default: "Default",
    compacted: "Context compacted",
};

static FRENCH: Words = Words {
    french: true,
    done: "Terminé",
    failed: "Échec",
    needs_you: "À vous",
    now: "à l'instant",
    new_conversation: "Nouvelle conversation",
    back: "Précédent",
    forward: "Suivant",
    sidebar: "Afficher ou masquer la barre latérale",
    start_in: "Démarrer une conversation dans",
    on: "sur",
    in_folder: "dans",
    no_project: "Aucun projet pour l'instant",
    looking: "Recherche de Boite",
    jump: "Aller au plus récent",
    copy: "Copier",
    send: "Envoyer",
    stop: "Arrêter",
    answer: "Répondre",
    skip: "Passer la question",
    type_answer: "Écrivez votre réponse",
    or_type_answer: "Ou écrivez votre propre réponse",
    waiting_approval: "En attente d'approbation",
    allow_once: "Autoriser une fois",
    always_allow: "Toujours autoriser",
    deny: "Refuser",
    denied: "Refusé",
    error_title: "L'agent n'a pas pu continuer",
    input: "Entrée",
    output: "Sortie",
    show_all: "Tout afficher",
    thinking: "Réflexion",
    dismiss: "Fermer",
    effort: "Effort",
    model: "Modèle",
    permissions: "Autorisations",
    default: "Par défaut",
    compacted: "Contexte compacté",
};

/// What a run of calls did, in the order the interface names them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Deed {
    Command,
    Read,
    Edit,
    Search,
    Web,
    Agent,
    Other,
}

impl Words {
    /// The system's language when Boite speaks it, English otherwise.
    pub fn of_system() -> &'static Self {
        Self::of(&sys_locale::get_locale().unwrap_or_default())
    }

    pub fn of(locale: &str) -> &'static Self {
        if locale.starts_with("fr") { &FRENCH } else { &ENGLISH }
    }

    fn either(&self, english: String, french: String) -> String {
        if self.french { french } else { english }
    }

    pub fn message(&self, name: &str) -> String {
        self.either(format!("Message {name}"), format!("Message à {name}"))
    }

    pub fn reply(&self, name: &str) -> String {
        self.either(format!("Reply to {name}"), format!("Répondre à {name}"))
    }

    pub fn decline(&self, name: &str) -> String {
        self.either(format!("Or decline, tell {name} what to do"), format!("Ou refusez, dites à {name} quoi faire"))
    }

    pub fn working_for(&self, time: &str) -> String {
        self.either(format!("Working for {time}"), format!("Travaille depuis {time}"))
    }

    pub fn worked_for(&self, time: &str) -> String {
        self.either(format!("Worked for {time}"), format!("A travaillé {time}"))
    }

    pub fn stopped_after(&self, time: &str) -> String {
        self.either(format!("Stopped after {time}"), format!("Arrêté après {time}"))
    }

    pub fn failed_at(&self, time: &str) -> String {
        self.either(format!("failed {time}"), format!("échec à {time}"))
    }

    pub fn more(&self, count: usize) -> String {
        self.either(format!("Show {count} more"), format!("Afficher {count} de plus"))
    }

    pub fn deeds(&self, deed: Deed, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        let (english, french) = match deed {
            Deed::Command => (format!("Ran {count} command{s}"), format!("{count} commande{s} lancée{s}")),
            Deed::Read => (format!("Read {count} file{s}"), format!("{count} fichier{s} lu{s}")),
            Deed::Edit => (format!("Changed {count} file{s}"), format!("{count} fichier{s} modifié{s}")),
            Deed::Search => {
                (format!("Searched the code {count} time{s}"), format!("{count} recherche{s} dans le code"))
            }
            Deed::Web => (format!("Read {count} page{s}"), format!("{count} page{s} lue{s}")),
            Deed::Agent => (format!("Delegated {count} task{s}"), format!("{count} tâche{s} déléguée{s}")),
            Deed::Other => (format!("Used {count} tool{s}"), format!("{count} outil{s} utilisé{s}")),
        };
        self.either(english, french)
    }

    pub fn phase(&self, phase: Phase) -> Option<&'static str> {
        let (english, french) = match phase {
            Phase::Starting => ("Starting agent", "Démarrage de l'agent"),
            Phase::Thinking => ("Thinking", "Réflexion"),
            Phase::Compacting => ("Compacting context", "Compactage du contexte"),
            Phase::Retrying => ("Retrying request", "Nouvel essai"),
            Phase::Tool => ("Running tool", "Outil en cours"),
            Phase::Waiting => ("Waiting for provider", "En attente du fournisseur"),
            Phase::Working => return None,
        };
        Some(if self.french { french } else { english })
    }

    pub fn mode(&self, mode: PermissionMode) -> &'static str {
        let (english, french) = match mode {
            PermissionMode::Default => ("Ask first", "Demander"),
            PermissionMode::AcceptEdits => ("Edit freely", "Modifier librement"),
            PermissionMode::BypassPermissions => ("Auto", "Auto"),
            PermissionMode::Yolo => ("No limits", "Sans limite"),
            PermissionMode::Plan => ("Plan", "Plan"),
            PermissionMode::DontAsk => ("Auto-deny", "Tout refuser"),
        };
        if self.french { french } else { english }
    }

    /// The name of a day, seen from today.
    pub fn day(&self, at: api::Time) -> String {
        let (at, today) = (local(at), Local::now().date_naive());
        if at.date_naive() == today {
            return self.either("Today".into(), "Aujourd'hui".into());
        }
        if Some(at.date_naive()) == today.checked_sub_days(Days::new(1)) {
            return self.either("Yesterday".into(), "Hier".into());
        }
        let year = if at.year() == today.year() { String::new() } else { format!(" {}", at.year()) };
        let (day, month) = (at.weekday().num_days_from_monday() as usize, at.month0() as usize);
        self.either(
            format!("{} {} {}{year}", DAYS[day], MONTHS[month], at.day()),
            format!("{} {} {}{year}", JOURS[day], at.day(), MOIS[month]),
        )
    }

    /// The time of a message, with its day when it is not of today.
    pub fn moment(&self, at: api::Time) -> String {
        let at = local(at);
        let day = at.weekday().num_days_from_monday() as usize;
        let time = self.either(at.format("%-I:%M %p").to_string(), at.format("%H:%M").to_string());
        match (at.date_naive() == Local::now().date_naive(), self.french) {
            (true, _) => time,
            (false, false) => format!("{} {time}", DAYS[day]),
            (false, true) => format!("{} {time}", JOURS[day]),
        }
    }

    /// How long ago, in the few letters a row has room for.
    pub fn ago(&self, at: api::Time) -> String {
        let minutes = (api::Time::now().0 - at.0) / 60_000;
        match minutes {
            ..1 => self.now.into(),
            1..60 => self.either(format!("{minutes}m"), format!("{minutes} min")),
            60..1440 => self.either(format!("{}h", minutes / 60), format!("{} h", minutes / 60)),
            _ => self.either(format!("{}d", minutes / 1440), format!("{} j", minutes / 1440)),
        }
    }
}

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const JOURS: [&str; 7] = ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MOIS: [&str; 12] =
    ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];

pub fn local(at: api::Time) -> DateTime<Local> {
    DateTime::from_timestamp_millis(at.0).unwrap_or_default().with_timezone(&Local)
}

/// A length of time, such as `4m 41s`, the same in both languages.
pub fn span(from: api::Time, to: api::Time) -> String {
    let seconds = (to.0 - from.0).max(0) / 1000;
    match seconds {
        ..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::Time;

    #[test]
    fn times_are_said_shortly_and_in_the_language_of_the_system() {
        let (english, french) = (Words::of("en_GB"), Words::of("fr-FR"));
        assert_eq!(span(Time(0), Time(281_000)), "4m 41s");
        assert_eq!(span(Time(5000), Time(0)), "0s", "clocks can disagree");
        assert_eq!(english.ago(Time(Time::now().0 - 7_200_000)), "2h");
        assert_eq!(french.ago(Time::now()), "à l'instant");
        assert_eq!((english.day(Time::now()), french.day(Time::now())), ("Today".into(), "Aujourd'hui".into()));
        assert_eq!(french.deeds(Deed::Command, 2), "2 commandes lancées");
        assert_eq!(english.deeds(Deed::Read, 1), "Read 1 file");
    }
}
