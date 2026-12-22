//! What the window says, in the words of `packages/ui/src/lib/strings`.

use crate::{experiments::Experiment, team::State, wave::Kind};
use api::{
    steps::Deed,
    threads::{PermissionMode, Phase},
    turns::TurnStatus,
};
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
    pub show_all: &'static str,
    pub thinking: &'static str,
    pub dismiss: &'static str,
    pub effort: &'static str,
    pub model: &'static str,
    pub permissions: &'static str,
    pub default: &'static str,
    pub answering: &'static str,
    pub stopped: &'static str,
    pub allowed: &'static str,
    pub steps: &'static str,
    pub unfold: &'static str,
    pub fold: &'static str,
    pub wave: &'static str,
    pub edit: &'static str,
    pub again: &'static str,
    pub resume: &'static str,
    pub fork: &'static str,
    pub taken: &'static str,
    pub put_back: &'static str,
    pub prompt_before: &'static str,
    pub prompt_next: &'static str,
    pub compacted: &'static str,
    pub changes: &'static str,
    pub open_score: &'static str,
    pub close_score: &'static str,
    pub not_begun: &'static str,
    pub given_by: &'static str,
    pub received: &'static str,
    pub binary: &'static str,
    pub granted: &'static str,
    pub show_diff: &'static str,
    pub hide_diff: &'static str,
    pub changed_files: &'static str,
    pub working: &'static str,
    pub experiments: &'static str,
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
    show_all: "Show all",
    thinking: "Thinking",
    dismiss: "Dismiss",
    effort: "Effort",
    model: "Model",
    permissions: "Permissions",
    default: "Default",
    answering: "Answering",
    stopped: "Stopped",
    allowed: "Allowed by you",
    steps: "Show the steps",
    unfold: "Show the wave of this turn",
    fold: "Fold",
    wave: "The work of this turn",
    edit: "Edit and send again from here",
    again: "Retry this answer",
    resume: "Resume",
    fork: "Fork from here",
    taken: "The rest of the conversation was taken back",
    put_back: "Put it back",
    prompt_before: "Previous message",
    prompt_next: "Next message",
    compacted: "Context compacted",
    changes: "Show what changed",
    open_score: "Open the score",
    close_score: "Close the score",
    not_begun: "Not started",
    given_by: "Given by",
    received: "Received from",
    binary: "Not a text",
    granted: "Allowed",
    show_diff: "Show diff",
    hide_diff: "Hide diff",
    changed_files: "Changed files",
    working: "Working for",
    experiments: "Experiments",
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
    show_all: "Tout afficher",
    thinking: "Réflexion",
    dismiss: "Fermer",
    effort: "Effort",
    model: "Modèle",
    permissions: "Autorisations",
    default: "Par défaut",
    answering: "Répond",
    stopped: "S'est arrêté",
    allowed: "Autorisé par vous",
    steps: "Voir les étapes",
    unfold: "Voir l'onde de ce tour",
    fold: "Replier",
    wave: "Le travail de ce tour",
    edit: "Modifier et renvoyer depuis ici",
    again: "Relancer cette réponse",
    resume: "Reprendre",
    fork: "Bifurquer depuis ici",
    taken: "La suite de la conversation est retirée",
    put_back: "La remettre",
    prompt_before: "Message précédent",
    prompt_next: "Message suivant",
    compacted: "Contexte compacté",
    changes: "Voir ce qui a changé",
    open_score: "Ouvrir la partition",
    close_score: "Fermer la partition",
    not_begun: "Pas commencé",
    given_by: "Confié par",
    received: "Reçu de",
    binary: "Ce n'est pas du texte",
    granted: "Autorisé",
    show_diff: "Voir le diff",
    hide_diff: "Masquer le diff",
    changed_files: "Fichiers modifiés",
    working: "Travaille depuis",
    experiments: "Expériences",
};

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

    /// What a step did once it is over, and what it does until then.
    pub fn verb(&self, kind: Kind, deed: Option<Deed>, over: bool) -> &'static str {
        let usual = match kind {
            Kind::Think => return self.tense(["Thought", "Thinking", "Réflexion", "Réfléchit"], over),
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

    /// A length of time, such as `4m 41s`. Its spaces do not break.
    pub fn lasted(&self, seconds: f32) -> String {
        let seconds = seconds.max(0.0) as u32;
        let (hours, minutes, rest) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
        match (hours, minutes) {
            (0, 0) => self.either(format!("{rest}s"), format!("{rest}\u{a0}s")),
            (0, _) => {
                self.either(format!("{minutes}m\u{a0}{rest:02}s"), format!("{minutes}\u{a0}min\u{a0}{rest:02}\u{a0}s"))
            }
            _ => self.either(format!("{hours}h\u{a0}{minutes:02}m"), format!("{hours}\u{a0}h\u{a0}{minutes:02}")),
        }
    }

    /// A round moment on a ruler.
    pub fn minutes(&self, seconds: f32) -> String {
        match (seconds as u32 / 3600, seconds as u32 % 3600 / 60) {
            (0, minutes) => self.either(format!("{minutes}m"), format!("{minutes}\u{a0}min")),
            (hours, 0) => self.either(format!("{hours}h"), format!("{hours}\u{a0}h")),
            _ => self.lasted(seconds),
        }
    }

    /// How long a turn worked, or how long until it was stopped.
    pub fn worked(&self, status: TurnStatus, seconds: f32) -> String {
        let time = self.lasted(seconds);
        match status {
            TurnStatus::Stopped => self.either(format!("Stopped after {time}"), format!("Arrêté après {time}")),
            TurnStatus::Queued | TurnStatus::Running | TurnStatus::Done | TurnStatus::Error => {
                self.either(format!("Worked for {time}"), format!("A travaillé {time}"))
            }
        }
    }

    /// When and how a turn ended.
    pub fn ended(&self, status: TurnStatus, at: api::Time) -> String {
        let (english, french) = match status {
            TurnStatus::Queued | TurnStatus::Running | TurnStatus::Done => ("done", "fini à"),
            TurnStatus::Error => ("failed", "échec à"),
            TurnStatus::Stopped => ("stopped", "arrêté à"),
        };
        format!("{} {}", if self.french { french } else { english }, self.moment(at))
    }

    pub fn exit(&self, code: i32) -> String {
        self.either(format!("Exit code {code}"), format!("Code de sortie {code}"))
    }

    pub fn issues(&self, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("{count} unsuccessful call{s}"), format!("{count} appel{s} non abouti{s}"))
    }

    /// Several things that were done, in one sentence.
    pub fn sentence(&self, clauses: &[String]) -> String {
        let mut said = String::new();
        for (at, clause) in clauses.iter().enumerate() {
            match at {
                0 => {
                    said += clause;
                    continue;
                }
                _ if at + 1 == clauses.len() => said += if self.french { " et " } else { " and " },
                _ => said += ", ",
            }
            said += &clause.to_lowercase();
        }
        said
    }

    /// When in a turn something began.
    pub fn since(&self, seconds: f32) -> String {
        let time = self.lasted(seconds);
        self.either(format!("at {time}"), format!("à {time}"))
    }

    pub fn weight(&self, bytes: u64) -> String {
        let kilo = (bytes + 512) / 1024;
        match kilo {
            ..1024 => self.either(format!("{kilo} KB"), format!("{kilo} ko")),
            _ => self.either(format!("{} MB", (kilo + 512) / 1024), format!("{} Mo", (kilo + 512) / 1024)),
        }
    }

    pub fn tried(&self, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("Attempted {count} call{s}"), format!("Tentative de {count} appel{s}"))
    }

    pub fn subagents(&self, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("{count} subagent{s}"), format!("{count} sous-agent{s}"))
    }

    /// How many of them are so.
    pub fn count(&self, state: State, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        let (english, french) = match state {
            State::Works => ("working", "au travail".into()),
            State::Waits if count == 1 => ("needs you", "vous attend".into()),
            State::Waits => ("need you", "vous attendent".into()),
            State::Done => ("done", format!("terminé{s}")),
            State::Failed => ("failed", "en erreur".into()),
            State::Stopped => ("stopped", format!("arrêté{s}")),
        };
        self.either(format!("{count} {english}"), format!("{count} {french}"))
    }

    /// How many subagents there are, and how many of them work or wait for the person.
    pub fn team(&self, all: usize, work: usize, wait: usize) -> String {
        let some = [(State::Works, work), (State::Waits, wait)].into_iter().filter(|(_, count)| *count > 0);
        let some = some.map(|(state, count)| format!(", {}", self.count(state, count)));
        self.subagents(all) + &some.collect::<String>()
    }

    /// The name of an experiment, and what it changes.
    pub const fn experiment(&self, one: Experiment) -> (&'static str, &'static str) {
        match (one, self.french) {
            (Experiment::Wave, false) => ("Wave", "The work of a turn as a wave: one mark a step, as long as it took."),
            (Experiment::Wave, true) => ("Onde", "Le travail d'un tour en onde : un trait par étape, à sa durée."),
            (Experiment::Score, false) => ("Score", "Subagents as lines on one clock, one under the other."),
            (Experiment::Score, true) => {
                ("Partition", "Les sous-agents en lignes l'une sous l'autre, à la même horloge.")
            }
        }
    }

    pub fn done_in(&self, seconds: f32) -> String {
        let time = self.lasted(seconds);
        self.either(format!("Done in {time}"), format!("Terminé en {time}"))
    }

    /// How long something took.
    pub fn within(&self, seconds: f32) -> String {
        let time = self.lasted(seconds);
        self.either(format!("in {time}"), format!("en {time}"))
    }

    pub fn more_lines(&self, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("Show {count} more line{s}"), format!("Voir {count} ligne{s} de plus"))
    }

    pub fn more_files(&self, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("{count} more file{s}"), format!("{count} autre{s} fichier{s}"))
    }

    pub fn lines(&self, count: u32) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("{count} line{s}"), format!("{count} ligne{s}"))
    }

    pub fn more(&self, count: usize) -> String {
        self.either(format!("Show {count} more"), format!("Afficher {count} de plus"))
    }

    pub fn deeds(&self, deed: Deed, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        let (english, french) = match deed {
            Deed::Command => (format!("Ran {count} command{s}"), format!("{count} commande{s} exécutée{s}")),
            Deed::Read => (format!("Read {count} file{s}"), format!("{count} fichier{s} lu{s}")),
            Deed::Edit => (format!("Changed {count} file{s}"), format!("{count} fichier{s} modifié{s}")),
            Deed::Search => {
                (format!("Searched the code {count} time{s}"), format!("{count} recherche{s} dans le code"))
            }
            Deed::Web => (format!("Fetched {count} page{s}"), format!("{count} page{s} récupérée{s}")),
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
    fn a_turn_says_how_long_it_took() {
        let said = |words: &str| [9.0, 202.4, 300.0, 3960.0].map(|seconds| Words::of(words).lasted(seconds));
        assert_eq!(said("en"), ["9s", "3m\u{a0}22s", "5m\u{a0}00s", "1h\u{a0}06m"]);
        assert_eq!(
            said("fr"),
            ["9\u{a0}s", "3\u{a0}min\u{a0}22\u{a0}s", "5\u{a0}min\u{a0}00\u{a0}s", "1\u{a0}h\u{a0}06"]
        );
    }

    #[test]
    fn times_are_said_shortly_and_in_the_language_of_the_system() {
        let (english, french) = (Words::of("en_GB"), Words::of("fr-FR"));
        assert_eq!(span(Time(0), Time(281_000)), "4m 41s");
        assert_eq!(span(Time(5000), Time(0)), "0s", "clocks can disagree");
        assert_eq!(english.ago(Time(Time::now().0 - 7_200_000)), "2h");
        assert_eq!(french.ago(Time::now()), "à l'instant");
        assert_eq!((english.day(Time::now()), french.day(Time::now())), ("Today".into(), "Aujourd'hui".into()));
        assert_eq!(french.deeds(Deed::Command, 2), "2 commandes exécutées");
        assert_eq!(english.deeds(Deed::Read, 1), "Read 1 file");
    }
}
