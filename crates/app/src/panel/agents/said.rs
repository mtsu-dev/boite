//! What a workflow says in the words of a person: its steps, its conditions, and why one did not end well. The core
//! writes the reasons in English, for the agents that read them.

use crate::{texts::Text, words::Words};
use api::{
    Time,
    workflows::{Condition, Instance, Node, Run, RunStatus, Shape, Step, StepStatus, Test},
};

/// The title of a step, or its name made one.
pub fn title(node: &Node) -> String {
    if node.title != node.id {
        return node.title.clone();
    }
    let words = node.id.split(['-', '_']).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    let mut letters = words.chars();
    letters.next().map_or_else(|| node.id.clone(), |first| first.to_uppercase().chain(letters).collect())
}

pub const fn status(status: StepStatus) -> Text {
    match status {
        StepStatus::Waiting => Text("Waiting", "En attente"),
        StepStatus::Running => Text("Running", "En cours"),
        StepStatus::Done => Text("Done", "Terminée"),
        StepStatus::Failed => Text("Failed", "En échec"),
        StepStatus::Skipped => Text("Skipped", "Sautée"),
        StepStatus::Stopped => Text("Stopped", "Arrêtée"),
    }
}

pub const fn stands(status: RunStatus) -> Text {
    match status {
        RunStatus::Running => Text("Running", "En cours"),
        RunStatus::Paused => Text("Paused", "En pause"),
        RunStatus::Done => Text("Done", "Terminé"),
        RunStatus::Failed => Text("Failed", "En échec"),
        RunStatus::Stopped => Text("Stopped", "Arrêté"),
    }
}

/// `review.verdict = "APPROVE"`: the path stays as the plan has it.
pub fn condition(words: &Words, condition: &Condition) -> String {
    let (text, value) = match &condition.test {
        Test::NotEmpty(true) | Test::Empty(false) => {
            (Text("{path} is not empty", "{path} n'est pas vide"), String::new())
        }
        Test::Empty(true) | Test::NotEmpty(false) => (Text("{path} is empty", "{path} est vide"), String::new()),
        Test::In(values) => (
            Text("{path} is one of {}", "{path} fait partie de {}"),
            values.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "),
        ),
        Test::NotEquals(value) => (Text("{path} ≠ {}", "{path} ≠ {}"), value.to_string()),
        Test::Equals(value) => (Text("{path} = {}", "{path} = {}"), value.to_string()),
    };
    words.say(text).replace("{path}", &condition.path).replace("{}", &value)
}

/// Why a run did not end well, with the step that it names first.
pub fn run_error(words: &Words, run: &Run, error: &str) -> String {
    let of = |node: &&Node| error.strip_prefix(&*node.title).is_some_and(|rest| rest.starts_with(": "));
    let Some(node) = run.nodes.iter().find(of) else { return known(words, error).unwrap_or_else(|| words.kept(error)) };
    let why = step_error(words, run, node, &error[node.title.len() + 2..]);
    words.say(Text("{step}: {}", "{step}\u{a0}: {}")).replace("{step}", &title(node)).replace("{}", &why)
}

/// Why a step did not.
pub fn step_error(words: &Words, run: &Run, node: &Node, error: &str) -> String {
    let step = run.plan.steps.iter().find(|step| step.id == node.id);
    if let Some(known) = known(words, error) {
        return known;
    }
    if let Some(detail) = error.strip_prefix("output retry: ") {
        return words
            .fill(Text("Correcting its answer failed: {}", "La correction de sa réponse a échoué\u{a0}: {}"), detail);
    }
    if let Some(detail) = error.strip_prefix("output: ") {
        return misshapen(words, step, detail);
    }
    spent(words, run, node, step, error).unwrap_or_else(|| words.kept(error))
}

/// Its answer is not what the plan promised.
fn misshapen(words: &Words, step: Option<&Step>, detail: &str) -> String {
    const FORMAT: Text = Text(
        "Its answer does not match the expected format ({}).",
        "Sa réponse ne correspond pas au format attendu ({}).",
    );
    const NOTHING: Text = Text(
        "Its answer did not include a result in the expected format.",
        "Sa réponse ne contenait pas de résultat au format attendu.",
    );
    const FIELDS: Text = Text(
        "Its answer did not include a result in the expected format, with {}.",
        "Sa réponse ne contenait pas de résultat au format attendu, avec {}.",
    );
    if detail != "the answer has no ```json block" {
        return words.fill(FORMAT, detail);
    }
    match step.and_then(|step| step.output.as_ref()) {
        Some(Shape::Object(fields)) if !fields.is_empty() => {
            words.fill(FIELDS, fields.keys().map(String::as_str).collect::<Vec<_>>().join(", "))
        }
        _ => words.say(NOTHING).into(),
    }
}

/// Its loop had all its rounds.
fn spent(words: &Words, run: &Run, node: &Node, step: Option<&Step>, error: &str) -> Option<String> {
    const SPENT: Text = Text(
        "{condition} still did not hold after {rounds} rounds of the loop from {from}; a retry runs one more round.",
        "{condition} n'était toujours pas vérifié après {rounds} tours de la boucle depuis {from}\u{a0}; une relance fait un tour de plus.",
    );
    let (rounds, _) = error.split_once(" still did not hold after ")?.1.split_once(" rounds of the loop from ")?;
    let repeat = step?.repeat.as_ref().filter(|_| node.exhausted == Some(true))?;
    let from = run.nodes.iter().find(|node| node.id == repeat.from).map_or_else(|| repeat.from.clone(), title);
    let said = words.say(SPENT).replace("{rounds}", rounds).replace("{from}", &from);
    Some(said.replace("{condition}", &condition(words, &repeat.until)))
}

/// The reasons that say the same of a run and of a step.
fn known(words: &Words, error: &str) -> Option<String> {
    let text = match error {
        "Stopped" => Text("Stopped on request.", "Arrêté à votre demande."),
        "Stopped with its thread" => Text("Stopped with its conversation.", "Arrêté avec sa conversation."),
        "The thread was archived." => {
            Text("Stopped: the conversation was archived.", "Arrêté\u{a0}: la conversation a été archivée.")
        }
        "Conversation deleted" => {
            Text("Stopped: the conversation was deleted.", "Arrêté\u{a0}: la conversation a été supprimée.")
        }
        "Not started: another step of the run failed" => NOT_STARTED,
        ON_REQUEST => Text("Skipped on request.", "Sautée à votre demande."),
        "waiting" => status(StepStatus::Waiting),
        "running" => status(StepStatus::Running),
        "done" => status(StepStatus::Done),
        "failed" => status(StepStatus::Failed),
        "skipped" => status(StepStatus::Skipped),
        "stopped" => status(StepStatus::Stopped),
        _ => return limit(words, error),
    };
    Some(words.say(text).into())
}

const NOT_STARTED: Text =
    Text("Not started: another step of the run failed.", "Pas démarrée\u{a0}: une autre étape du workflow a échoué.");
/// What the core keeps of a step that a person skipped.
pub const ON_REQUEST: &str = "Skipped on request";

/// It would run more often than it may.
fn limit(words: &Words, error: &str) -> Option<String> {
    const MANY: Text = Text(
        "{count} executions would pass this run's limit of {max} ({used} used); raise limits.maxSteps up to {cap}{list}.",
        "{count} exécutions dépasseraient la limite de {max} de ce workflow ({used} déjà faites)\u{a0}; relevez limits.maxSteps, jusqu'à {cap}{list}.",
    );
    const ONE: Text = Text(
        "1 execution would pass this run's limit of {max} ({used} used); raise limits.maxSteps up to {cap}{list}.",
        "1 exécution dépasserait la limite de {max} de ce workflow ({used} déjà faites)\u{a0}; relevez limits.maxSteps, jusqu'à {cap}{list}.",
    );
    const LIST: Text = Text(" or narrow the list", " ou réduisez la liste");
    if !error.contains(" would pass this run's limit of ") {
        return None;
    }
    let mut numbers = error.split(|letter: char| !letter.is_ascii_digit()).filter(|digits| !digits.is_empty());
    let [count, max, used, cap] = [(); 4].map(|()| numbers.next());
    let list = if error.ends_with(LIST.0) { words.say(LIST) } else { "" };
    let said = words.say(if count? == "1" { ONE } else { MANY }).replace("{count}", count?).replace("{max}", max?);
    Some(said.replace("{used}", used?).replace("{cap}", cap?).replace("{list}", list))
}

/// How long some executions worked in all, their earlier attempts too, and since when it would be had they never
/// rested: what waits, a pause or a restart does not count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Worked {
    Never,
    Since(Time),
    For(Time, Time),
}

pub fn worked<'a>(all: impl Iterator<Item = &'a Instance>, now: Time) -> Worked {
    let (mut spans, mut is_live) = (Vec::new(), false);
    for one in all {
        let earlier = one.previous_attempts.iter().map(|old| (old.started_at, old.finished_at));
        spans.extend(earlier.filter_map(|(from, to)| Some((from?.0, to.or(from)?.0))));
        let Some(from) = one.started_at else { continue };
        let runs = one.status == StepStatus::Running && one.finished_at.is_none();
        is_live |= runs;
        let until = if runs { Time(now.0.max(from.0)) } else { from };
        spans.push((from.0, one.finished_at.unwrap_or(until).0));
    }
    spans.sort_unstable();
    let Some(&(first, _)) = spans.first() else { return Worked::Never };
    let (mut sum, mut end) = (0, first);
    for (from, to) in spans {
        sum += (to - from.max(end)).max(0);
        end = end.max(to);
    }
    if is_live { Worked::Since(Time(now.0 - sum)) } else { Worked::For(Time(first), Time(first + sum)) }
}

pub const TOKENS: Text = Text("{} tokens", "{} jetons");

/// How many tokens some executions used: how many are known, and whether that is all of them.
pub fn tokens<'a>(words: &Words, all: impl Iterator<Item = &'a Instance>, sum: Option<u64>, is_part: bool) -> String {
    let (mut known, mut started, mut own) = (0, 0, 0);
    for one in all.filter(|one| one.started_at.is_some() || one.usage.is_some()) {
        started += 1;
        if let Some(usage) = &one.usage {
            known += 1;
            own += usage.tokens();
        }
    }
    let used = sum.unwrap_or(own);
    if known == 0 && used == 0 {
        return words.say(Text("Tokens unknown", "Jetons inconnus")).into();
    }
    let text = if is_part || known < started { Text("{} tokens (partial)", "{} jetons (partiel)") } else { TOKENS };
    words.fill(text, words.short(used))
}

/// Whether steps wait for the person to let them go on after this one.
pub fn is_held(run: &Run, node: &Node) -> bool {
    let is_checkpoint = || run.plan.steps.iter().any(|step| step.id == node.id && step.checkpoint);
    super::list::is_live(run) && node.status == StepStatus::Done && node.continued != Some(true) && is_checkpoint()
}

/// Whether a step has something that can be run again.
pub fn is_broken(node: &Node) -> bool {
    let is = |status| matches!(status, StepStatus::Failed | StepStatus::Stopped);
    is(node.status) || node.instances.iter().any(|one| is(one.status))
}

pub fn can_retry(run: &Run) -> bool {
    run.status != RunStatus::Done && run.nodes.iter().any(is_broken)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(from: i64, to: Option<i64>, status: StepStatus) -> Instance {
        Instance { started_at: Some(Time(from)), finished_at: to.map(Time), status, ..Instance::default() }
    }

    #[test]
    fn only_the_time_at_work_counts() {
        let over = [one(100, Some(200), StepStatus::Done), one(150, Some(250), StepStatus::Done)];
        assert_eq!(worked(over.iter(), Time(900)), Worked::For(Time(100), Time(250)));
        // The rest between two of them is left out.
        let live = [one(100, Some(200), StepStatus::Done), one(500, None, StepStatus::Running)];
        assert_eq!(worked(live.iter(), Time(900)), Worked::Since(Time(400)));
        assert_eq!(worked(live.iter(), Time(950)), Worked::Since(Time(400)), "the clock starts from one moment");
        assert_eq!(worked([].iter(), Time(900)), Worked::Never);
    }

    #[test]
    fn the_reasons_of_the_core_are_said_for_people() {
        let words = Words::of("fr");
        let said = "12 executions would pass this run's limit of 40 (30 used); raise limits.maxSteps up to 200 or narrow the list";
        assert_eq!(
            known(words, said).unwrap(),
            "12 exécutions dépasseraient la limite de 40 de ce workflow (30 déjà faites)\u{a0}; relevez limits.maxSteps, jusqu'à 200 ou réduisez la liste."
        );
        assert_eq!(known(words, "Not started: another step of the run failed").unwrap(), words.say(NOT_STARTED));
        assert_eq!(known(words, "The disk is full"), None);
    }
}
