//! The sentences of the window that have a name, a number or a time in them.

use crate::{
    order::{Awaited, State},
    team,
    texts::Text,
    words::{Counted, Words},
};
use api::{messages::Role, providers::Choice, pulls::PullState, steps::Deed, threads::PermissionMode};

impl Words {
    pub fn new_in(&self, project: &str) -> String {
        self.either(format!("New conversation in {project}"), format!("Nouvelle conversation dans {project}"))
    }

    pub fn delete_named(&self, title: &str) -> String {
        self.either(format!("Delete \"{title}\""), format!("Supprimer « {title} »"))
    }

    pub fn actions_of(&self, project: &str) -> String {
        self.either(format!("Actions of {project}"), format!("Actions de {project}"))
    }

    /// An account by its name. The core calls the first one "Default", in English.
    pub fn account<'a>(&self, label: &'a str) -> &'a str {
        if label == "Default" { self.say(Text("Default", "Par défaut")) } else { label }
    }

    pub fn idle(&self, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("{count} inactive project{s}"), format!("{count} projet{s} inactif{s}"))
    }

    /// A word for how a conversation stands, unless the time says it all.
    pub fn state(&self, state: State) -> Option<&'static str> {
        let (english, french) = match state {
            State::Waits => ("Needs you", "Vous attend"),
            State::Failed => ("Failed", "Échec"),
            State::Stopped => ("Stopped", "Arrêté"),
            State::Works => ("Working", "En cours"),
            State::Awaits(Awaited::Crew) => ("Subagents", "Sous-agents"),
            State::Awaits(Awaited::Monitor) => ("Monitoring", "Surveille"),
            State::Awaits(Awaited::Checks) => ("CI running", "CI en cours"),
            State::Awaits(Awaited::Shell) => ("Command", "Commande"),
            State::Awaits(Awaited::Agent) => ("Agent", "Agent"),
            State::Awaits(Awaited::Workflow) => ("Workflow", "Workflow"),
            State::Awaits(Awaited::Other) => ("Background", "Arrière-plan"),
            State::Queued => ("Queued", "En attente"),
            State::New => ("Done", "Terminé"),
            State::Rests => return None,
        };
        Some(if self.french { french } else { english })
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

    /// What a count beside the name of a project says to who cannot see its mark.
    pub fn counted(&self, project: &str, count: usize, what: Counted) -> String {
        let (english, french) = match what {
            Counted::Waiting => ("waiting on you", "vous attendent"),
            Counted::Failed => ("failed", "en échec"),
            Counted::Working => ("working", "en cours"),
            Counted::Done => ("done", "terminées"),
            Counted::Archived => ("archived", "archivées"),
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

    /// What to do for a conversation that waits: with the question, or with the command.
    pub fn answer_what(&self, asked: &str) -> String {
        self.either(format!("Answer: {asked}"), format!("Répondre : {asked}"))
    }

    pub fn allow_what(&self, call: &str) -> String {
        self.either(format!("Allow or deny: {call}"), format!("Autoriser ou refuser : {call}"))
    }

    /// When a mochi wakes by itself, and for what.
    pub fn next_wake(&self, at: api::Time, what: &str) -> String {
        let (when, what) = (self.due(at), what.trim_end_matches(['.', ' ']));
        self.either(format!("Next: {when}, {what}"), format!("Prochain réveil : {when}, {what}"))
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

    /// What an agent does in each of them.
    pub fn mode_line(&self, mode: PermissionMode) -> &'static str {
        let (english, french) = match mode {
            PermissionMode::Default => {
                ("Reads freely, asks before edits and commands", "Lit librement, demande avant d'écrire ou d'exécuter")
            }
            PermissionMode::AcceptEdits => {
                ("Edits files freely, asks before commands", "Modifie librement, demande avant les commandes")
            }
            PermissionMode::BypassPermissions => {
                ("Runs all but what the agent flags as risky", "Lance tout, sauf ce que l'agent juge risqué")
            }
            PermissionMode::Yolo => {
                ("Approves every request, even the risky ones", "Approuve tout, même ce qui est risqué")
            }
            PermissionMode::Plan => ("Plans only, changes nothing", "Planifie seulement, ne change rien"),
            PermissionMode::DontAsk => {
                ("Refuses anything that needs asking", "Refuse tout ce qui demanderait une autorisation")
            }
        };
        if self.french { french } else { english }
    }

    /// The name of a level of effort or of a speed, which the agents only name in English.
    pub fn level<'a>(&self, level: &'a Choice) -> &'a str {
        let (english, french) = match &*level.id {
            "none" => ("None", "Aucun"),
            "off" => ("Off", "Désactivé"),
            "minimal" => ("Minimal", "Minimal"),
            "low" => ("Low", "Faible"),
            "medium" => ("Medium", "Moyen"),
            "high" => ("High", "Élevé"),
            "xhigh" => ("Extra high", "Très élevé"),
            "max" => ("Max", "Max"),
            "ultra" | "ultrathink" => ("Ultra", "Ultra"),
            "fast" | "priority" => ("Fast", "Rapide"),
            "ultrafast" => ("Ultrafast", "Ultra rapide"),
            "flex" => ("Economy", "Économique"),
            _ => return &level.label,
        };
        if self.french { french } else { english }
    }

    /// The same after the name of what it sets.
    pub fn in_a_line(&self, level: &str) -> String {
        self.either(level.into(), level.to_lowercase())
    }

    pub fn switch_to(&self, agent: &str) -> String {
        self.either(format!("Switch this conversation to {agent}?"), format!("Passer cette conversation à {agent} ?"))
    }

    pub fn switch_keeps(&self, agent: &str) -> String {
        self.either(
            format!(
                "{agent} starts a new session that receives about 20K tokens of this conversation: its last compaction \
                 summary, or excerpts of the opening, then the latest exchanges. The rest stays in the history, but \
                 {agent} does not read it. Nothing is compacted."
            ),
            format!(
                "{agent} démarre une nouvelle session qui reçoit environ 20 000 jetons de cette conversation : son dernier \
                 résumé de compaction, ou des extraits du début, puis les derniers échanges. Le reste reste dans \
                 l'historique, mais {agent} ne le lit pas. Rien n'est compacté."
            ),
        )
    }

    pub fn room_left(&self, percent: u32) -> String {
        self.either(format!("{percent}% context left"), format!("{percent} % de contexte restant"))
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

    pub fn not_sent(&self, why: &str) -> String {
        self.either(format!("Not sent: {why}"), format!("Non envoyé : {why}"))
    }

    pub fn files(&self, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("{count} file{s}"), format!("{count} fichier{s}"))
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

    pub fn exit(&self, code: i32) -> String {
        self.either(format!("Exit code {code}"), format!("Code de sortie {code}"))
    }

    pub fn issues(&self, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        self.either(format!("{count} unsuccessful call{s}"), format!("{count} appel{s} non abouti{s}"))
    }

    pub fn weight(&self, bytes: u64) -> String {
        let kilo = ((bytes + 512) / 1024).max(1);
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
    pub fn count(&self, state: team::State, count: usize) -> String {
        let s = if count == 1 { "" } else { "s" };
        let (english, french) = match state {
            team::State::Works => ("working", "au travail".into()),
            team::State::Waits if count == 1 => ("needs you", "vous attend".into()),
            team::State::Waits => ("need you", "vous attendent".into()),
            team::State::Done => ("done", format!("terminé{s}")),
            team::State::Failed => ("failed", "en erreur".into()),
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
        self.either(format!("Show {count} more"), format!("Voir {count} de plus"))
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_done_is_counted() {
        let (english, french) = (Words::of("en"), Words::of("fr"));
        assert_eq!(french.deeds(Deed::Command, 2), "2 commandes exécutées");
        assert_eq!(english.deeds(Deed::Read, 1), "Read 1 file");
    }
}
