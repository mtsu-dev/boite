//! What a subagent does, and how many of them do it: the card, the line over the box and their rows say it with these.

use crate::{
    order::Awaited,
    team::{Doing, State},
    texts::{Text, WORKS},
    words::Words,
};
use api::{Time, steps::Deed, workflows::RunStatus};

const USES: Text = Text("Running {}", "Utilise {}");
const RUN_LINE: Text = Text("{steps} · started {}", "{steps} · lancé {}");
const DONE_OF: Text = Text("{done} of {} done", "{done} sur {} terminé");
const DONE_OF_MANY: Text = Text("{done} of {} done", "{done} sur {} terminés");

impl Words {
    /// What one that is at work does now.
    pub fn doing(&self, doing: Option<&Doing>) -> String {
        let text = match doing {
            None => WORKS,
            Some(Doing::Queued) => Text("Queued", "En file d'attente"),
            Some(Doing::At(phase)) => return self.phase(*phase).unwrap_or(self.say(WORKS)).into(),
            Some(Doing::Uses(tool)) => match Deed::named(tool) {
                Some(Deed::Command) => Text("Running a command", "Exécute une commande"),
                Some(Deed::Read) => Text("Reading a file", "Lit un fichier"),
                Some(Deed::Edit) => Text("Editing a file", "Modifie un fichier"),
                Some(Deed::Search) => Text("Searching the code", "Cherche dans le code"),
                Some(Deed::Web) => Text("Reading the web", "Lit le web"),
                Some(Deed::Agent) => Text("Delegating a task", "Délègue une tâche"),
                Some(Deed::Other) | None => return self.fill(USES, tool),
            },
            Some(Doing::Awaits(what)) => match what {
                Awaited::Shell => Text("Waiting for a command", "Attend une commande"),
                Awaited::Checks => Text("Waiting for CI", "Attend la CI"),
                Awaited::Monitor => Text("Monitoring", "Surveille"),
                Awaited::Agent => Text("Waiting for an agent", "Attend un agent"),
                Awaited::Workflow => Text("Waiting for a workflow", "Attend un workflow"),
                Awaited::Crew => Text("Waiting for its subagents", "Attend ses sous-agents"),
                Awaited::Other => Text("Waiting for background work", "Attend un travail en arrière-plan"),
            },
        };
        self.say(text).into()
    }

    /// How a subagent stands, for who cannot see its mark.
    pub const fn stands(&self, state: State) -> &'static str {
        self.say(match state {
            State::Works => WORKS,
            State::Waits => Text("Needs you", "Vous attend"),
            State::Done => Text("Done", "Terminé"),
            State::Failed => Text("Failed", "Échec"),
            State::Stopped => Text("Stopped", "Arrêté"),
        })
    }

    /// How a workflow stands.
    pub const fn goes(&self, status: RunStatus) -> &'static str {
        self.say(match status {
            RunStatus::Running => Text("Running", "En cours"),
            RunStatus::Paused => Text("Paused", "En pause"),
            RunStatus::Done => Text("Done", "Terminé"),
            RunStatus::Failed => Text("Failed", "Échec"),
            RunStatus::Stopped => Text("Stopped", "Arrêté"),
        })
    }

    /// How far a workflow is, and when it began: those of one plan share a name.
    pub fn run_line(&self, steps: &str, began: Time) -> String {
        self.fill(RUN_LINE, self.clock(began)).replace("{steps}", steps)
    }

    /// How far those of one wave are.
    pub fn done_of(&self, done: usize, all: usize) -> String {
        self.fill(if done > 1 { DONE_OF_MANY } else { DONE_OF }, all).replace("{done}", &done.to_string())
    }

    /// What a conversation waits for, in one number: a workflow counts for its steps at work, and for itself between
    /// two of them.
    pub fn waiting_on(&self, agents: usize, runs: usize) -> String {
        match (agents, runs) {
            (0, 0) => self.say(Text("Working", "Travaille")).into(),
            (0, 1) => self.say(Text("Waiting on 1 workflow", "En attente d'un workflow")).into(),
            (0, _) => self.fill(Text("Waiting on {} workflows", "En attente de {} workflows"), runs),
            (1, _) => self.say(Text("Waiting on 1 subagent", "En attente d'un sous-agent")).into(),
            _ => self.fill(Text("Waiting on {} subagents", "En attente de {} sous-agents"), agents),
        }
    }

    /// Those that an agent runs by itself, which are no conversation. They are `more` beside others.
    pub fn natives(&self, count: usize, agent: &str, more: bool) -> String {
        let text = match (count, more) {
            (1, false) => Text("Waiting on 1 agent of {}", "En attente d'un agent de {}"),
            (_, false) => Text("Waiting on {count} agents of {}", "En attente de {count} agents de {}"),
            (_, true) => Text("{count} more of {}", "{count} de plus chez {}"),
        };
        self.fill(text, agent).replace("{count}", &count.to_string())
    }
}
