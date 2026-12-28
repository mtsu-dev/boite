//! The step that the turn of a mochi is on, in a few words.

use crate::{texts::Text, words::Words};
use api::{
    steps::Deed,
    threads::{Phase, Progress},
};

/// What is said of its turn when it comes after another, and of what waits for the person.
pub const QUEUED: Text = Text("Queued", "En file");
pub const WAITS: Text = Text("Waiting for you", "Vous attend");
pub const FAILED: Text = Text("Its last turn failed", "Son dernier tour a échoué");
pub const NEEDS_ACCOUNT: Text = Text("Needs an account", "A besoin d’un compte");

const WRITES: Text = Text("Writing its answer", "Rédige sa réponse");
const USES: Text = Text("Using {}", "Utilise {}");
const USES_ONE: Text = Text("Using a tool", "Utilise un outil");

/// By the phase of its turn, else by what is written of the call it made: `Bash`, `Bash: npm test`, or a title.
pub fn said(words: &Words, progress: Option<&Progress>, activity: Option<&str>) -> Option<String> {
    let phase = progress.and_then(|progress| match progress.phase {
        Phase::Thinking => Some(Text("Thinking", "Réfléchit")),
        Phase::Compacting => Some(Text("Compacting its context", "Compacte son contexte")),
        Phase::Starting => Some(Text("Getting started", "Se lance")),
        Phase::Retrying => Some(Text("Retrying a request", "Relance une requête")),
        Phase::Waiting => Some(Text("Waiting for the model", "Attend le modèle")),
        Phase::Working => Some(WRITES),
        Phase::Tool => None,
    });
    if let Some(phase) = phase {
        return Some(words.say(phase).into());
    }
    let detail = progress.and_then(|progress| progress.detail.as_deref()).map(str::trim);
    let title = detail.filter(|detail| !detail.is_empty() && !is_tool(detail));
    let activity = activity.map(str::trim).filter(|activity| !activity.is_empty());
    let about = activity.map(|activity| match activity.split_once(": ") {
        Some((tool, about)) if is_tool(tool) => about.to_string(),
        _ if is_tool(activity) => uses(words, activity),
        _ => words.kept(activity),
    });
    let named = detail.filter(|detail| is_tool(detail)).map(|tool| uses(words, tool));
    let none = || progress.map(|_| words.say(USES_ONE).into());
    title.map(Into::into).or(about).or(named).or_else(none)
}

/// Whether this is the name of a tool, and says nothing of what it does.
fn is_tool(said: &str) -> bool {
    said.starts_with(|first: char| first.is_ascii_alphabetic())
        && said.chars().all(|one| one.is_ascii_alphanumeric() || matches!(one, '_' | '.' | '-'))
}

fn uses(words: &Words, tool: &str) -> String {
    let text = match Deed::named(tool) {
        Some(Deed::Command) => Text("Running a command", "Lance une commande"),
        Some(Deed::Edit) => Text("Editing a file", "Modifie un fichier"),
        Some(Deed::Read) => Text("Reading a file", "Lit un fichier"),
        Some(Deed::Search) => Text("Searching the files", "Cherche dans les fichiers"),
        Some(Deed::Web) => Text("Searching the web", "Cherche sur le web"),
        Some(Deed::Agent) => Text("Handing work to a subagent", "Confie du travail à un sous-agent"),
        Some(Deed::Other) | None => return words.fill(USES, tool),
    };
    words.say(text).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_said_by_its_phase_then_by_its_call() {
        let progress = |phase, detail: Option<&str>| {
            let json = serde_json::json!({ "turnId": uuid(), "phase": phase, "detail": detail, "at": 0, "since": 0 });
            serde_json::from_value::<Progress>(json).unwrap()
        };
        let french = Words::of("fr");
        let said = |progress: &Progress, activity| said(french, Some(progress), activity).unwrap();
        assert_eq!(said(&progress("working", None), Some("Bash: npm test")), "Rédige sa réponse");
        assert_eq!(said(&progress("tool", Some("Bash")), Some("Bash: npm test")), "npm test");
        assert_eq!(said(&progress("tool", Some("Bash")), None), "Lance une commande");
        assert_eq!(said(&progress("tool", Some("Run the tests")), Some("Bash: npm test")), "Run the tests");
        assert_eq!(said(&progress("tool", None), Some("Telescope")), "Utilise Telescope");
        assert_eq!(said(&progress("tool", None), None), "Utilise un outil");
        assert_eq!(super::said(french, None, None), None);
    }

    fn uuid() -> &'static str {
        "trn_00000000000000000001"
    }
}
