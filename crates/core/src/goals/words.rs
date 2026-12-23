//! What a goal or a loop says to its agent and to the person, and what it reads in an answer.

use crate::words::start;
use api::activity::{ActivityKind, ActivityTurn, Loop};

pub const REACHED: &str = "[BOITE_GOAL_COMPLETE]";
pub const BLOCKED: &str = "[BOITE_GOAL_BLOCKED]";
/// How much of the answer of a turn of a loop is kept.
const SUMMARY: usize = 4000;

/// `/cost` is no answer, `/home/me/notes.md` is.
pub fn is_command(said: &str) -> bool {
    let name = said.split_whitespace().next().and_then(|word| word.strip_prefix('/'));
    name.is_some_and(|name| !name.is_empty() && name.chars().all(|it| it.is_ascii_alphanumeric() || "-_:".contains(it)))
}

/// The answer, without what it says to us.
pub fn without_claims(texts: &[String]) -> String {
    let texts = texts.join("\n");
    let lines = texts.lines().filter(|line| ![REACHED, BLOCKED].contains(&line.trim()));
    lines.collect::<Vec<_>>().join("\n").trim().into()
}

pub fn summary(texts: &[String]) -> String {
    start(&without_claims(texts), SUMMARY)
}

/// The line a text ends with, unless it is code.
pub fn last_line(text: &str) -> Option<&str> {
    let is_fence = |line: &&str| ["```", "~~~"].iter().any(|fence| line.trim_start().starts_with(fence));
    let line = text.lines().rfind(|line| !line.trim().is_empty())?;
    let is_code = line.starts_with("    ") || line.starts_with('\t') || text.lines().filter(is_fence).count() % 2 == 1;
    (!is_code).then_some(line.trim())
}

/// A loop as a person types it.
pub fn typed(Loop { prompt, interval_ms, max_iterations, .. }: &Loop) -> String {
    let pace = match (*interval_ms, max_iterations) {
        (0, Some(times)) => format!("{times}x"),
        (ms, _) if ms % 3_600_000 == 0 => format!("{}h", ms / 3_600_000),
        (ms, _) if ms % 60_000 == 0 => format!("{}m", ms / 60_000),
        (ms, _) => format!("{}s", ms as f64 / 1000.0),
    };
    format!("/loop {pace} {prompt}")
}

/// What is to be done, without the command that says so.
pub fn task(kind: ActivityKind, said: &str) -> &str {
    match kind {
        ActivityKind::Goal => said.trim_start_matches("/goal ").trim_start(),
        ActivityKind::Loop => said.strip_prefix("/loop ").and_then(|said| said.split_once(' ')).map_or(said, |it| it.1),
    }
}

/// The same for the agent, with what it has to know.
pub fn told(ActivityTurn { kind, iteration }: ActivityTurn, said: &str) -> String {
    let task = task(kind, said);
    match kind {
        ActivityKind::Goal => format!(
            "Work toward this goal: {task}\nContinue until the objective is achieved. When you have verified \
             completion, end your answer with {REACHED} alone on its own line, outside code blocks. If blocked or \
             waiting for user input, explain what is missing and end with {BLOCKED} alone on its own line, outside code \
             blocks. If you wait on subagents or a workflow you started, end your turn: Boite holds the goal until \
             their results come back.\nTask tracking is optional. Use it only when steps help you and the user. If \
             useful, use your native planning tool (Codex: update_plan; Claude: TodoWrite or TaskCreate/TaskUpdate) and \
             update its statuses as you verify results. Boite displays those task updates in this thread. The Boite \
             goal already exists; do not create a second goal or use legacy Boite todo tools."
        ),
        ActivityKind::Loop => format!(
            "Iteration {iteration}. Execute the following task once for this iteration. Boite owns the repetition and \
             stopping count; do not start another loop or repeat the task yourself. Report the result of this \
             iteration.\n{task}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::activity::{Course, CourseStatus};

    #[test]
    fn what_an_answer_ends_with() {
        for (text, claims) in [
            ("done\n\n  [BOITE_GOAL_COMPLETE] \n\n", true),
            ("[BOITE_GOAL_COMPLETE]\nor not", false),
            ("say [BOITE_GOAL_COMPLETE]", false),
            ("```\n[BOITE_GOAL_COMPLETE]", false),
            ("```\ncode\n```\n[BOITE_GOAL_COMPLETE]", true),
            ("    [BOITE_GOAL_COMPLETE]", false),
        ] {
            assert_eq!(last_line(text) == Some(REACHED), claims, "{text}");
        }
    }

    #[test]
    fn a_loop_reads_as_it_is_typed() {
        for (interval_ms, max_iterations, expected) in [
            (300_000, None, "/loop 5m 3x look"),
            (7_200_000, Some(4), "/loop 2h 3x look"),
            (90_000, None, "/loop 90s 3x look"),
            (1_500, None, "/loop 1.5s 3x look"),
            (0, Some(3), "/loop 3x 3x look"),
        ] {
            let course = Course { status: CourseStatus::Active, iterations: 0, error: None };
            let prompt = "3x look".into();
            let it = Loop { prompt, interval_ms, max_iterations, course, next_run_at: None, history: vec![] };
            let said = typed(&it);
            assert_eq!((&*said, task(ActivityKind::Loop, &said)), (expected, "3x look"));
        }
    }
}
