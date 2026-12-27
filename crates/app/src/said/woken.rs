//! What woke an agent, in the words of the person: the core writes it in English, whoever reads.

use crate::{mochis::sheet::MORNING, texts::Text, theme::icon, words::Words};
use api::turns::Operation;

const PULL: Text = Text("Pull request #{}", "Pull request #{}");
const JOB_ENDED: Text = Text("Job ended", "Tâche terminée");
const RESTARTED: Text = Text("Resumed after a restart", "Reprise après un redémarrage");
const WITH_CHOSEN: Text =
    Text("Resumed with the selected account or model", "Reprise avec le compte ou le modèle choisi");
/// The core says this one in other words as well.
const SWITCHED_AWAY: &str = "Resumed after switching away from a usage limit";

/// How a turn begins that the core started again, as the core says it.
const OPENINGS: [Text; 13] = [
    RESTARTED,
    WITH_CHOSEN,
    Text("Resumed after a crash", "Reprise après un arrêt inattendu"),
    Text("Resumed after an error", "Reprise après une erreur"),
    Text("Resumed after a compaction", "Reprise après une compaction"),
    Text("Resumed after background work was interrupted", "Reprise après un travail en arrière-plan interrompu"),
    Text("Resumed after the usage limit reset", "Reprise après la remise à zéro de la limite d'usage"),
    Text("Resumed interrupted work", "Reprise du travail interrompu"),
    Text("Scheduled wake", "Réveil programmé"),
    Text("Resumed: the {} update failed", "Reprise\u{a0}: la mise à jour de {} a échoué"),
    Text(
        "Resumed: the {} update waits for other turns",
        "Reprise\u{a0}: la mise à jour de {} attend d'autres conversations",
    ),
    Text("Resumed: the {} update no longer waits", "Reprise\u{a0}: la mise à jour de {} n'est plus en attente"),
    Text("Resumed after the {} update", "Reprise après la mise à jour de {}"),
];

/// What happened to a mochi.
const EVENTS: [Text; 6] = [
    Text("Just created", "Vient d'être créé"),
    Text("Reset", "Remis à zéro"),
    Text("Instructions changed", "Instructions modifiées"),
    Text("Just merged", "Vient d'être fusionné"),
    Text("1 project event", "1 événement de projet"),
    Text("{} project events", "{} événements de projet"),
];

/// What became of a workflow.
const WORKFLOWS: [Text; 3] = [
    Text("Workflow output did not match", "La réponse de l'étape ne correspondait pas au format attendu"),
    Text("Workflow \"{}\" finished", "Workflow «\u{a0}{}\u{a0}» terminé"),
    Text("Workflow \"{}\" failed", "Workflow «\u{a0}{}\u{a0}» en échec"),
];
const WAITS: Text = Text("Workflow \"{}\" waits after {steps}", "Workflow «\u{a0}{}\u{a0}» attend après {steps}");

/// One of these, when it is what was said, with the name that stands in it.
fn known(words: &Words, among: &[Text], said: &str) -> Option<String> {
    among.iter().find_map(|text| match text.0.split_once("{}") {
        None => (said == text.0).then(|| words.say(*text).into()),
        Some((before, after)) => {
            let name = said.strip_prefix(before)?.strip_suffix(after)?;
            (!name.is_empty()).then(|| words.fill(*text, name))
        }
    })
}

/// The icon and the name of what wakes an agent, and what the core calls it.
fn kind(operation: Operation) -> Option<(char, Text, &'static str)> {
    Some(match operation {
        Operation::Routine => (icon::CALENDAR, Text("Routine", "Routine"), "Routine"),
        Operation::Event => (icon::ZAP, Text("Woken up", "Réveil"), "Agent event"),
        Operation::PullRequest => {
            (icon::PULL_OPEN, Text("Pull request update", "Mise à jour de la pull request"), "Pull request update")
        }
        Operation::Delegation => (icon::BOT, Text("Agent delegation", "Délégation"), "Agent delegation"),
        Operation::Coordination => {
            (icon::ASKS, Text("Agent coordination", "Coordination entre agents"), "Agent coordination")
        }
        Operation::Background => (
            icon::GAUGE,
            Text("Background work finished", "Travail en arrière-plan terminé"),
            "Background work finished",
        ),
        Operation::Resume => (icon::ROTATE, RESTARTED, RESTARTED.0),
        Operation::Compact | Operation::Keepalive => return None,
    })
}

/// Its icon, where it came from, and what happened. A number of a pull request goes with its kind.
pub(super) fn split(words: &Words, operation: Operation, said: &str) -> Option<(char, String, String)> {
    let (mark, name, called) = kind(operation)?;
    let said = said.trim();
    if let Some(opening) = known(words, &OPENINGS, said) {
        return Some((mark, opening, String::new()));
    }
    if said == SWITCHED_AWAY {
        return Some((mark, words.say(WITH_CHOSEN).into(), String::new()));
    }
    let (name, mut rest) = (words.say(name), said);
    for lead in [called, name] {
        if rest == lead {
            return Some((mark, name.into(), String::new()));
        }
        let after = rest.strip_prefix(lead);
        if let Some(cut) = after.and_then(|after| [", ", " · ", ": "].iter().find_map(|sign| after.strip_prefix(sign)))
        {
            rest = cut.trim();
            break;
        }
    }
    let one = rest.strip_prefix('#').filter(|_| operation == Operation::PullRequest && !rest.contains(';'));
    let one = one.and_then(|rest| rest.split_once(':'));
    if let Some((number, said)) =
        one.filter(|(number, _)| !number.is_empty() && number.bytes().all(|sign| sign.is_ascii_digit()))
    {
        return Some((mark, words.fill(PULL, number), said.trim().into()));
    }
    let own = match operation {
        Operation::Background => known(words, &[JOB_ENDED], rest),
        Operation::Event => known(words, &EVENTS, rest),
        Operation::Routine => known(words, &[MORNING], rest),
        Operation::Delegation => known(words, &WORKFLOWS, rest).or_else(|| waits(words, rest)),
        _ => None,
    };
    Some((mark, name.into(), own.unwrap_or_else(|| rest.into())))
}

/// A workflow that a person lets go on.
fn waits(words: &Words, said: &str) -> Option<String> {
    let (name, steps) = said.strip_prefix("Workflow \"")?.rsplit_once("\" waits after ")?;
    Some(words.fill(WAITS, name).replace("{steps}", steps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_says_where_it_comes_from_and_what_happened() {
        let words = Words::of("fr");
        let says = |operation, said: &str, origin: &str, result: &str| {
            let (_, one, two) = split(words, operation, said).unwrap();
            assert_eq!((&*one, &*two), (origin, result), "{said}");
        };
        says(Operation::PullRequest, "Pull request update, #904: checks passed", "Pull request #904", "checks passed");
        says(Operation::Routine, "Routine: Water the plants", "Routine", "Water the plants");
        says(Operation::Routine, "Routine: Morning brief", "Routine", "Point du matin");
        says(Operation::Event, "Agent event", "Réveil", "");
        says(Operation::Event, "3 project events", "Réveil", "3 événements de projet");
        says(Operation::Resume, "#1: no number", "Reprise après un redémarrage", "#1: no number");
        says(Operation::Resume, "Resumed after an error", "Reprise après une erreur", "");
        says(
            Operation::Resume,
            "Resumed: the Echo update failed",
            "Reprise\u{a0}: la mise à jour de Echo a échoué",
            "",
        );
        let waits = "Workflow «\u{a0}Count\u{a0}» attend après the bikes";
        says(Operation::Delegation, "Workflow \"Count\" waits after the bikes", "Délégation", waits);
        says(
            Operation::Delegation,
            "Workflow \"Count\" finished",
            "Délégation",
            "Workflow «\u{a0}Count\u{a0}» terminé",
        );
    }
}
