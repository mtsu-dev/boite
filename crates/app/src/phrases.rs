//! The sentences of the window that have a name, a number or a time in them.

mod crew;
mod deeds;

use crate::{
    mochis::sheet::MORNING,
    order::{Awaited, State},
    team,
    texts::{RUNNING, Text},
    words::Words,
};
use api::{messages::Role, providers::Choice, pulls::PullState, steps::Deed, threads::Phase};

/// The conversations of a project that are counted beside its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Counted {
    Waiting,
    Failed,
    Working,
    Done,
    Archived,
}

impl Words {
    /// An account by its name. The core calls the first one "Default", in English.
    pub fn account<'a>(&self, label: &'a str) -> &'a str {
        if label == "Default" { self.say(crate::texts::DEFAULT) } else { label }
    }

    /// A word for how a conversation stands, unless the time says it all.
    pub fn state(&self, state: State) -> Option<&'static str> {
        let text = match state {
            State::Waits => Text("Needs you", "Vous attend"),
            State::Failed => Text("Failed", "Échec"),
            State::Stopped => Text("Stopped", "Arrêté"),
            State::Works => Text("Working", "En cours"),
            State::Awaits(Awaited::Crew) => Text("Subagents", "Sous-agents"),
            State::Awaits(Awaited::Monitor) => Text("Monitoring", "Surveille"),
            State::Awaits(Awaited::Checks) => Text("CI running", "CI en cours"),
            State::Awaits(Awaited::Shell) => Text("Command", "Commande"),
            State::Awaits(Awaited::Agent) => Text("Agent", "Agent"),
            State::Awaits(Awaited::Workflow) => Text("Workflow", "Workflow"),
            State::Awaits(Awaited::Other) => Text("Background", "Arrière-plan"),
            State::Queued => Text("Queued", "En attente"),
            State::New => Text("Done", "Terminé"),
            State::Rests => return None,
        };
        Some(self.say(text))
    }

    /// How many subagents are at work, or wait for the person.
    pub fn crew(&self, count: usize, asks: bool) -> String {
        match (count, asks) {
            (1, false) => self.either("1 subagent at work".into(), "1 sous-agent au travail".into()),
            (_, false) => self.either(format!("{count} subagents at work"), format!("{count} sous-agents au travail")),
            (1, true) => self.either("1 subagent needs you".into(), "1 sous-agent vous attend".into()),
            (_, true) => {
                self.either(format!("{count} subagents need you"), format!("{count} sous-agents vous attendent"))
            }
        }
    }

    /// Both, where they stand under one number.
    pub fn crews(&self, all: usize, asking: usize) -> String {
        if asking == 0 || asking == all {
            return self.crew(all, asking > 0);
        }
        format!("{}, {}", self.crew(all, false), self.count(team::State::Waits, asking))
    }

    /// What a count beside the name of a project says to who cannot see its mark.
    pub fn counted(&self, project: &str, count: usize, what: Counted) -> String {
        let (english, french) = match what {
            Counted::Waiting => ("need you", "vous attendent"),
            Counted::Failed => ("failed", "en échec"),
            Counted::Working => ("working", "en cours"),
            Counted::Done => ("done", if count == 1 { "terminée" } else { "terminées" }),
            Counted::Archived => ("archived", if count == 1 { "archivée" } else { "archivées" }),
        };
        self.either(format!("{project}: {count} {english}"), format!("{project} : {count} {french}"))
    }

    pub fn pull(&self, number: u64, state: PullState, failing: bool) -> String {
        let (english, french) = match state {
            PullState::Open if failing => ("open, checks failing", "ouverte, vérifications en échec"),
            PullState::Open => ("open", "ouverte"),
            PullState::Merged => ("merged", "fusionnée"),
            PullState::Closed => ("closed", "fermée"),
        };
        self.either(format!("Pull request {number} {english}"), format!("Pull request {number} {french}"))
    }

    /// When a mochi wakes by itself, and for what.
    pub fn next_wake(&self, at: api::Time, what: &str) -> String {
        // The brief of the morning keeps the name that the core gave it.
        let what = if what == MORNING.0 { self.say(MORNING) } else { what };
        let (when, what) = (self.wakes(at), what.trim_end_matches(['.', ' ']));
        self.either(format!("Next: {when}, {what}"), format!("Réveil {when}, {what}"))
    }

    pub fn new_replies(&self, count: u32) -> String {
        let (y, s) = if count == 1 { ("y", "") } else { ("ies", "s") };
        self.either(format!("{count} new repl{y}"), format!("{count} nouvelle{s} réponse{s}"))
    }

    /// Words of a message, after who said them.
    pub fn said_by(&self, role: Role, said: &str) -> String {
        match role {
            Role::User => self.either(format!("You: {said}"), format!("Vous : {said}")),
            Role::Assistant => self.either(format!("Agent: {said}"), format!("Agent : {said}")),
            Role::System => said.into(),
        }
    }

    /// What something is, before its name.
    pub fn named(&self, what: Text, name: &str) -> String {
        self.either(format!("{}: {name}", what.0), format!("{}\u{a0}: {name}", what.1))
    }

    /// The name of a level of effort or of a speed, which the agents only name in English.
    pub fn level<'a>(&self, level: &'a Choice) -> &'a str {
        let text = match &*level.id {
            "none" => Text("None", "Aucun"),
            "off" => Text("Off", "Désactivé"),
            "minimal" => Text("Minimal", "Minimal"),
            "low" => Text("Low", "Faible"),
            "medium" => Text("Medium", "Moyen"),
            "high" => Text("High", "Élevé"),
            "xhigh" => Text("Extra high", "Très élevé"),
            "max" => Text("Max", "Max"),
            "ultra" | "ultrathink" => Text("Ultra", "Ultra"),
            "fast" | "priority" => Text("Fast", "Rapide"),
            "ultrafast" => Text("Ultrafast", "Ultra rapide"),
            "flex" => Text("Economy", "Économique"),
            _ => return &level.label,
        };
        self.say(text)
    }

    /// A number whose thousands are apart.
    pub fn grouped(&self, number: u64) -> String {
        let digits = number.to_string();
        let mut said = String::new();
        for (at, digit) in digits.chars().enumerate() {
            if at > 0 && (digits.len() - at).is_multiple_of(3) {
                said.push(if self.french { '\u{202f}' } else { ',' });
            }
            said.push(digit);
        }
        said
    }

    pub fn files(&self, count: usize) -> String {
        let s = plural(count);
        self.either(format!("{count} file{s}"), format!("{count} fichier{s}"))
    }

    pub fn issues(&self, count: usize) -> String {
        let s = plural(count);
        self.either(format!("{count} unsuccessful call{s}"), format!("{count} appel{s} non abouti{s}"))
    }

    pub fn weight(&self, bytes: u64) -> String {
        if bytes < 1024 {
            return self.either(format!("{bytes} B"), format!("{bytes} o"));
        }
        let kilo = (bytes + 512) / 1024;
        match kilo {
            _ if bytes < 1024 => self.either(format!("{bytes} B"), format!("{bytes} o")),
            ..1024 => self.either(format!("{kilo} KB"), format!("{kilo} ko")),
            1024..0x10_0000 => {
                self.either(format!("{} MB", (kilo + 512) / 1024), format!("{} Mo", (kilo + 512) / 1024))
            }
            _ => {
                let giga = format!("{:.1}", bytes as f64 / f64::from(1 << 30));
                self.either(format!("{giga} GB"), format!("{} Go", giga.replace('.', ",")))
            }
        }
    }

    pub fn tried(&self, count: usize) -> String {
        let s = plural(count);
        self.either(format!("Attempted {count} call{s}"), format!("Tentative de {count} appel{s}"))
    }

    pub fn subagents(&self, count: usize) -> String {
        let s = plural(count);
        self.either(format!("{count} subagent{s}"), format!("{count} sous-agent{s}"))
    }

    /// How many of them are so.
    pub fn count(&self, state: team::State, count: usize) -> String {
        let s = plural(count);
        let (english, french) = match state {
            team::State::Works => ("working", "au travail".into()),
            team::State::Waits if count == 1 => ("needs you", "vous attend".into()),
            team::State::Waits => ("need you", "vous attendent".into()),
            team::State::Done => ("done", format!("terminé{s}")),
            team::State::Failed => ("failed", "en échec".into()),
            team::State::Stopped => ("stopped", format!("arrêté{s}")),
        };
        self.either(format!("{count} {english}"), format!("{count} {french}"))
    }

    /// How many subagents there are, and how many of them work or wait for the person.
    pub fn team(&self, all: usize, work: usize, wait: usize) -> String {
        let some = [(team::State::Works, work), (team::State::Waits, wait)].into_iter().filter(|(_, count)| *count > 0);
        let some = some.map(|(state, count)| format!(", {}", self.count(state, count)));
        self.subagents(all) + &some.collect::<String>()
    }

    pub fn more_lines(&self, count: usize) -> String {
        let s = plural(count);
        self.either(format!("Show {count} more line{s}"), format!("Voir {count} ligne{s} de plus"))
    }

    pub fn more_files(&self, count: usize) -> String {
        let s = plural(count);
        self.either(format!("{count} more file{s}"), format!("{count} autre{s} fichier{s}"))
    }

    pub fn lines(&self, count: u32) -> String {
        let s = plural(count as usize);
        self.either(format!("{count} line{s}"), format!("{count} ligne{s}"))
    }

    pub fn deeds(&self, deed: Deed, count: usize) -> String {
        let s = plural(count);
        let (english, french) = match deed {
            Deed::Command => (format!("Ran {count} command{s}"), format!("{count} commande{s} exécutée{s}")),
            Deed::Read => (format!("Read {count} file{s}"), format!("{count} fichier{s} lu{s}")),
            Deed::Edit => (format!("Changed {count} file{s}"), format!("{count} fichier{s} modifié{s}")),
            Deed::Search if count == 1 => ("Searched the code once".into(), "Une recherche dans le code".into()),
            Deed::Search => {
                (format!("Searched the code {count} time{s}"), format!("{count} recherche{s} dans le code"))
            }
            Deed::Web => (format!("Fetched {count} page{s}"), format!("{count} page{s} récupérée{s}")),
            Deed::Agent => (format!("Delegated {count} task{s}"), format!("{count} tâche{s} déléguée{s}")),
            Deed::Other => (format!("Used {count} tool{s}"), format!("{count} outil{s} utilisé{s}")),
        };
        self.either(english, french)
    }

    pub fn web_searches(&self, count: usize) -> String {
        match count {
            1 => self.either("Searched the web once".into(), "Une recherche sur le web".into()),
            _ => self.either(format!("Searched the web {count} times"), format!("{count} recherches sur le web")),
        }
    }

    /// Several things that were done, in one sentence.
    pub fn sentence(&self, clauses: &[String]) -> String {
        let after = |(at, clause): (usize, &String)| if at == 0 { clause.clone() } else { clause.to_lowercase() };
        self.list(&clauses.iter().enumerate().map(after).collect::<Vec<_>>())
    }

    /// Several names, the last after an "and".
    pub fn list(&self, names: &[impl AsRef<str>]) -> String {
        let names: Vec<_> = names.iter().map(AsRef::as_ref).collect();
        match &*names {
            [] => String::new(),
            [one] => one.to_string(),
            [first @ .., last] => format!("{}{}{last}", first.join(", "), if self.french { " et " } else { " and " }),
        }
    }

    pub fn open_card(&self, name: &str, key: Option<&str>) -> String {
        match key {
            Some(key) => {
                self.either(format!("Open {name}, or press {key}"), format!("Ouvrir {name}, ou appuyer sur {key}"))
            }
            None => self.either(format!("Open {name}"), format!("Ouvrir {name}")),
        }
    }

    /// How the checks of a pull request go.
    pub fn checks_of(&self, total: usize, running: usize, failed: usize) -> String {
        let said = [
            (total, "checks"),
            (running, self.say(RUNNING)),
            (failed, if self.french { "en échec" } else { "failing" }),
        ];
        let said = said.into_iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{count} {what}"));
        said.collect::<Vec<_>>().join(", ")
    }

    pub fn iterations(&self, count: u32) -> String {
        let (one, un) = (if count == 1 { "" } else { "s" }, if count > 1 { "s" } else { "" });
        self.either(format!("{count} iteration{one}"), format!("{count} itération{un}"))
    }

    pub fn ahead(&self, ahead: u32, behind: u32) -> String {
        let said = [
            (ahead, if self.french { "en avance" } else { "ahead" }),
            (behind, if self.french { "en retard" } else { "behind" }),
        ];
        let said = said.into_iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{count} {what}"));
        said.collect::<Vec<_>>().join(", ")
    }

    /// A count in few signs: `950`, `12.3K`, `1.2M`, `2.6B`.
    pub fn short(&self, count: u64) -> String {
        let (value, unit) = match count {
            ..1_000 => return count.to_string(),
            1_000..999_950 => (count as f64 / 1e3, self.either("K".to_string(), " k".into())),
            999_950..999_950_000 => (count as f64 / 1e6, self.either("M".to_string(), " M".into())),
            999_950_000..999_950_000_000 => (count as f64 / 1e9, self.either("B".to_string(), " Md".into())),
            _ => (count as f64 / 1e12, self.either("T".to_string(), " Bn".into())),
        };
        let value = format!("{value:.1}");
        let value = value.strip_suffix(".0").unwrap_or(&value);
        if self.french { value.replace('.', ",") + &unit } else { value.to_string() + &unit }
    }

    pub fn set_to(&self, what: &str, value: &str) -> String {
        self.either(format!("{what}: {value}"), format!("{what} : {value}"))
    }

    pub fn go_to_message(&self, number: usize, said: &str) -> String {
        self.either(format!("Go to message {number}: {said}"), format!("Aller au message {number} : {said}"))
    }

    /// What a turn used: what went in, what came out, and what the provider remembered.
    pub fn used(&self, usage: &api::turns::Usage) -> [String; 3] {
        let [read, wrote, kept, keeps] =
            [usage.input_tokens, usage.output_tokens, usage.cache_read_tokens, usage.cache_write_tokens]
                .map(|count| self.short(count));
        [
            self.either(format!("{read} input tokens"), format!("{read} jetons en entrée")),
            self.either(format!("{wrote} output tokens"), format!("{wrote} jetons en sortie")),
            self.either(
                format!("{kept} read from the cache, {keeps} written to it"),
                format!("{kept} lus depuis le cache, {keeps} écrits dedans"),
            ),
        ]
    }

    pub fn cost(&self, dollars: f64) -> String {
        let dollars = format!("{dollars:.2}");
        self.either(format!("${dollars} at API prices"), format!("{} $ au prix de l'API", dollars.replace('.', ",")))
    }

    pub fn phase(&self, phase: Phase) -> Option<&'static str> {
        let text = match phase {
            Phase::Starting => Text("Starting agent", "Démarrage de l'agent"),
            Phase::Thinking => Text("Thinking", "Réflexion"),
            Phase::Compacting => Text("Compacting context", "Compactage du contexte"),
            Phase::Retrying => Text("Retrying request", "Nouvel essai"),
            Phase::Tool => Text("Running tool", "Outil en cours"),
            Phase::Waiting => Text("Waiting for provider", "En attente du fournisseur"),
            Phase::Working => return None,
        };
        Some(self.say(text))
    }
}

/// The letter that both languages add to a word for more than one.
fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_wake_of_a_mochi_is_said_with_what_it_does() {
        let at = api::Time(api::Time::now().0 + 86_400_000 * 40);
        let said = |words: &str| Words::of(words).next_wake(at, "Morning brief.");
        assert!(said("en").starts_with("Next: "), "{}", said("en"));
        assert!(said("fr").starts_with("Réveil ") && !said("fr").ends_with('.'), "{}", said("fr"));
    }

    #[test]
    fn what_was_done_is_counted() {
        let (english, french) = (Words::of("en"), Words::of("fr"));
        assert_eq!(french.deeds(Deed::Command, 2), "2 commandes exécutées");
        assert_eq!(english.deeds(Deed::Read, 1), "Read 1 file");
    }

    #[test]
    fn a_small_file_is_said_by_its_bytes() {
        let said = |bytes| (Words::of("en").weight(bytes), Words::of("fr").weight(bytes));
        assert_eq!(said(215), ("215 B".into(), "215 o".into()));
        assert_eq!(said(1536), ("2 KB".into(), "2 ko".into()));
        assert_eq!(said(3 << 20), ("3 MB".into(), "3 Mo".into()));
    }

    #[test]
    fn a_large_count_is_said_in_few_signs() {
        let said = |count| (Words::of("en").short(count), Words::of("fr").short(count));
        assert_eq!(said(950), ("950".into(), "950".into()));
        assert_eq!(said(12_340), ("12.3K".into(), "12,3 k".into()));
        assert_eq!(said(200_000), ("200K".into(), "200 k".into()));
        assert_eq!(said(1_250_000), ("1.2M".into(), "1,2 M".into()));
        assert_eq!(said(999_960), ("1M".into(), "1 M".into()));
        assert_eq!(said(2_588_300_000), ("2.6B".into(), "2,6 Md".into()));
        assert_eq!(said(999_960_000), ("1B".into(), "1 Md".into()));
        assert_eq!(said(3_210_000_000_000), ("3.2T".into(), "3,2 Bn".into()));
    }
}
