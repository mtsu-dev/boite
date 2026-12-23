//! What the commands on subagents print.

use crate::boite::word;
use anyhow::Result;
use api::{
    Time,
    letters::Letter,
    providers::Choice,
    team::{Child, Config, ModelChoice, Need, PauseOrigin, Team},
    threads::{BackgroundWait, Interruption, Thread, ThreadStatus},
    turns::TurnStatus,
    workflows::{Run, RunStatus},
};
use serde_json::json;

pub fn choice(it: &ModelChoice) -> String {
    let default = it.default_effort.as_ref().map(|effort| format!(" (default {effort})")).unwrap_or_default();
    let efforts = match &it.efforts[..] {
        [] => " (no reasoning levels)".into(),
        efforts => format!(" effort={}{default}", efforts.join("|")),
    };
    // The id is what `--speed` stores and a list shows; a label that says something else stands in front of it.
    let tier = |Choice { id, label, .. }: &Choice| match (id.trim(), label.trim()) {
        ("", label) => label.to_string(),
        (id, label) if label.is_empty() || label.eq_ignore_ascii_case(id) => id.into(),
        (id, label) => format!("{label} ({id})"),
    };
    let speeds = it.speeds.iter().map(tier).collect::<Vec<_>>().join("|");
    let speeds = if speeds.is_empty() { speeds } else { format!(" speed={speeds}") };
    let media = if it.media.is_empty() { String::new() } else { format!(" reads={}", it.media.join("|")) };
    let current = if it.current { " [this conversation]" } else { "" };
    format!("{}/{} {}{efforts}{speeds}{media}{current}", it.provider_id, it.model, json!(it.name))
}

pub fn summary(team: &Team, children: &[Row], runs: &[Run], owner: bool) -> String {
    let states: Vec<_> = children.iter().map(Row::state).collect();
    let count = |wanted: &[&str]| states.iter().filter(|state| wanted.contains(state)).count();
    let interrupted = match count(&["interrupted"]) {
        0 => String::new(),
        some => format!(", {some} interrupted"),
    };
    let running = runs.iter().filter(|run| run.status == RunStatus::Running).count();
    let workflows = match runs.len() {
        0 => String::new(),
        1 => "; 1 workflow".into(),
        some => format!("; {some} workflows"),
    };
    format!(
        "subagents: {}; {} running, {} waiting, {} done, {} failed, {} stopped{interrupted}{workflows}",
        state_of_team(&team.config, owner),
        count(&["queued", "running", "approval", "question"]) + running,
        count(&["waiting"]),
        count(&["done"]),
        count(&["failed"]),
        count(&["stopped"]),
    )
}

pub fn state_of_team(config: &Config, owner: bool) -> String {
    if !config.enabled {
        return "off".into();
    }
    if !config.paused {
        return "on".into();
    }
    let by = config.paused_by.unwrap_or(PauseOrigin::Owner);
    let (who, how) = match by {
        PauseOrigin::Owner => ("by the owner", "the owner resumes it in Subagents > Settings"),
        PauseOrigin::Stop => {
            ("by the owner's Stop", "boite delegate resume after the owner writes to this conversation again")
        }
        PauseOrigin::Agent => ("by its agent", "boite delegate resume"),
        PauseOrigin::Restart => ("by a restart", "boite delegate resume"),
    };
    format!("paused {who} ({})", if owner { "boite delegate resume" } else { how })
}

/// A child, with its conversation read.
pub struct Row<'a> {
    pub child: &'a Child,
    pub thread: Thread,
}

pub fn rows(children: &[Child]) -> Result<Vec<Row<'_>>> {
    children.iter().map(|child| Ok(Row { child, thread: child.thread.read()? })).collect()
}

impl Row<'_> {
    /// `question`: it waits for an answer. `approval`: for a permission, which only the user gives. `waiting`: its turn
    /// ended on work that will wake it. `interrupted`: that work ended without doing so.
    pub fn state(&self) -> &'static str {
        let blocks = |need: &&Need| matches!(need, Need::Permission { .. } | Need::Question { blocking: true, .. });
        match self.thread.status {
            ThreadStatus::Waiting => {
                return match self.child.needs_input.iter().find(blocks) {
                    Some(Need::Question { .. }) => "question",
                    _ => "approval",
                };
            }
            ThreadStatus::Queued => return "queued",
            ThreadStatus::Running => return "running",
            ThreadStatus::Idle | ThreadStatus::Error => {}
        }
        match &self.thread.background_wait {
            Some(BackgroundWait::Waiting { .. }) => return "waiting",
            Some(BackgroundWait::Interrupted { .. }) => return "interrupted",
            None => {}
        }
        match self.child.last_turn.as_ref().map(|turn| turn.status) {
            Some(TurnStatus::Done) => "done",
            Some(TurnStatus::Error) => "failed",
            Some(TurnStatus::Stopped) => "stopped",
            Some(TurnStatus::Queued) => "queued",
            Some(TurnStatus::Running) => "running",
            None => "idle",
        }
    }

    fn is_active(&self) -> bool {
        matches!(self.thread.status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting)
    }

    pub fn is_busy(&self) -> bool {
        self.is_active() || matches!(self.thread.background_wait, Some(BackgroundWait::Waiting { .. }))
    }

    /// `codex/gpt-6.3-astra effort=high speed=priority`.
    pub fn route(&self) -> String {
        let Thread { provider_id, model, effort, speed, context_mode, .. } = &self.thread;
        let named = |name: &str, value: &Option<String>| {
            value.as_ref().map(|value| format!(" {name}={value}")).unwrap_or_default()
        };
        let context = context_mode.as_ref().map(|context| {
            format!(" context={}{}", context.label, if context.rules.is_some() { "+rules" } else { "" })
        });
        format!(
            "{provider_id}/{}{}{}{}",
            model.as_deref().unwrap_or("default"),
            named("effort", effort),
            named("speed", speed),
            context.unwrap_or_default()
        )
    }

    pub fn lines(&self, detailed: bool) -> Vec<String> {
        let (now, thread, id) = (Time::now(), &self.thread, self.thread.id);
        let wait = thread.background_wait.as_ref();
        let end = match (wait, &self.child.last_turn) {
            _ if self.is_busy() => now,
            (Some(BackgroundWait::Interrupted { at, .. }), _) => *at,
            (_, Some(turn)) => turn.finished_at.unwrap_or(now),
            _ => now,
        };
        let time = elapsed(thread.created_at, end);
        let there = self.child.machine.as_ref().map(|machine| format!(" on {}", machine.name)).unwrap_or_default();
        let mut lines = vec![format!("{id} {} {time} {}{there} {}", self.state(), self.route(), json!(thread.title))];
        match wait {
            Some(BackgroundWait::Waiting { r#for, since, .. }) => {
                lines.push(format!("  waiting for: {} ({})", one_line(r#for, 200), elapsed(*since, now)));
            }
            Some(BackgroundWait::Interrupted { r#for, reason, .. }) => {
                let why = match reason {
                    Interruption::Cancelled => "the task was cancelled",
                    Interruption::NoLongerReported => "its agent stopped reporting the task (its process ended)",
                    Interruption::SessionEnded => "its agent process was ended",
                    Interruption::CoreRestarted => "Boite or the PC restarted",
                };
                lines.push(format!(
                    "  interrupted: {} ended without waking it ({why}); boite send {id} \"<instruction>\" resumes it",
                    one_line(r#for, 200)
                ));
            }
            None => {}
        }
        lines.extend(self.child.needs_input.iter().map(|need| need.line(id)));
        lines.extend(self.child.worktree.iter().map(|worktree| format!("  {}", worktree.line())));
        lines.extend(self.result(wait.is_some(), detailed));
        lines
    }

    /// What its last turn answered, or how to read that. One that waits for its work only said how far it is.
    fn result(&self, checkpoint: bool, detailed: bool) -> Option<String> {
        let result = self.child.result.as_ref().filter(|_| !self.is_active())?;
        let read = self.child.result_ref.map(|at| format!("boite delegate result {} {}", at.agent_id, at.turn_id));
        let read = read.unwrap_or_else(|| "boite delegate list --details".into());
        let what = if checkpoint { "checkpoint" } else { "result" };
        if !detailed {
            return Some(format!("  {what}: {read}"));
        }
        let rest = if result.chars().count() > 300 { format!(" (full: {read})") } else { String::new() };
        Some(format!("  {what}: {}{rest}", one_line(result, 300)))
    }
}

/// `42s`, `3m05s`, `1h02m`.
pub fn elapsed(from: Time, to: Time) -> String {
    let seconds = (to.0 - from.0).max(0).saturating_add(500) / 1000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m{:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h{:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

pub fn one_line(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= most { flat } else { flat.chars().take(most - 3).collect::<String>() + "..." }
}

/// What a letter became: the answer to a question its child waited on, or mail for its next turn.
pub fn receipt(letter: &Letter) -> [String; 3] {
    let (what, then) = match &letter.answered {
        Some(question) => (format!("answered: question {question}"), "It goes on with that answer."),
        None => (
            format!("status: {}", word(&letter.status)),
            "Delivered at its next tool boundary or turn. A receipt is not an answer.",
        ),
    };
    [format!("message: {}", letter.id), what, then.into()]
}

#[cfg(test)]
mod tests {
    use super::{elapsed, one_line};
    use api::Time;

    #[test]
    fn times_and_texts_are_short() {
        for (ms, expected) in [(-5, "0s"), (42_400, "42s"), (185_000, "3m05s"), (3_720_000, "1h02m")] {
            assert_eq!(elapsed(Time(0), Time(ms)), expected);
        }
        assert_eq!(one_line("a  b\nc", 5), "a b c");
        assert_eq!(one_line("abcdefgh", 6), "abc...");
    }
}
