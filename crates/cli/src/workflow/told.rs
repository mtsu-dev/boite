//! How a run and its steps are printed.

use crate::delegate::elapsed;
use api::{
    Time,
    workflows::{Instance, Node, Run, RunStatus, StepStatus},
};
use serde_json::{Value, json};

/// A run as `boite delegate list` shows it, among the subagents.
pub fn row(run: &Run, now: Time) -> String {
    let all = run.nodes.iter().flat_map(|node| &node.instances);
    let count = |wanted: &[StepStatus]| all.clone().filter(|one| wanted.contains(&one.status)).count();
    let total = run.nodes.iter().map(|node| node.instances.len().max(1)).sum::<usize>();
    let failed = match count(&[StepStatus::Failed]) {
        0 => String::new(),
        failed => format!(" failed={failed}"),
    };
    format!(
        "{} workflow {} {} steps={}/{total}{failed} {}",
        run.id,
        run.status.word(),
        elapsed(run.created_at, run.finished_at.unwrap_or(now)),
        count(&[StepStatus::Done, StepStatus::Skipped]),
        json!(run.name)
    )
}

/// What a run is without what its steps said.
pub fn brief(run: &Run) -> Value {
    let execution = |one: &Instance| {
        json!({
            "key": one.key, "label": one.label, "status": one.status, "threadId": one.thread_id,
            "error": one.error.as_deref().map(short), "previousAttempts": before(one),
        })
    };
    let nodes = run.nodes.iter().map(|node| {
        json!({
            "id": node.id, "status": node.status, "round": node.round, "error": node.error.as_deref().map(short),
            "instances": node.instances.iter().map(execution).collect::<Vec<_>>(),
        })
    });
    json!({
        "id": run.id, "name": run.name, "status": run.status, "error": run.error.as_deref().map(short),
        "limits": run.limits, "usage": run.usage, "nodes": nodes.collect::<Vec<_>>(),
    })
}

/// The conversations that a retry replaced.
fn before(one: &Instance) -> Vec<String> {
    one.previous_attempts.iter().map(|before| before.thread_id.to_string()).collect()
}

pub fn lines(run: &Run) -> Vec<String> {
    let mut lines = head(run, true);
    lines.extend(run.nodes.iter().map(|node| step(run, node, false)));
    lines
}

pub fn head(run: &Run, is_detailed: bool) -> Vec<String> {
    let error = run.error.as_deref().map(|error| if is_detailed { error.into() } else { short(error) });
    let error = error.map(|error| format!(" ({error})")).unwrap_or_default();
    let executions = run.nodes.iter().map(|node| node.instances.len() + node.spent.unwrap_or(0)).sum::<usize>();
    vec![
        format!("run: {}", run.id),
        format!("name: {}", run.name),
        format!("status: {}{error}", run.status.word()),
        format!("executions: {executions}/{}", run.limits.max_steps),
    ]
}

pub fn step(run: &Run, node: &Node, is_detailed: bool) -> String {
    let mark = match node.status {
        StepStatus::Waiting => "[ ]",
        StepStatus::Running => "[>]",
        StepStatus::Done => "[x]",
        StepStatus::Failed => "[!]",
        StepStatus::Skipped => "[-]",
        StepStatus::Stopped => "[s]",
    };
    let mut line = format!("{mark} {}", node.id);
    if node.for_each.is_some() {
        let done = node.instances.iter().filter(|one| one.status == StepStatus::Done).count();
        line += &format!(" {done}/{}", node.instances.len());
    }
    if let Some(round) = node.round {
        line += &format!(" round={round}");
    }
    line += &format!(" {}", node.status.word());
    let is_checkpoint = run.plan.steps.iter().any(|step| step.id == node.id && step.checkpoint);
    let is_open = matches!(run.status, RunStatus::Running | RunStatus::Paused);
    if is_open && is_checkpoint && node.status == StepStatus::Done && node.continued != Some(true) {
        line += " checkpoint: waiting for boite workflow continue";
    }
    if let Some((one, model)) = node.instances.iter().find_map(|one| Some((one, one.model.as_ref()?))) {
        line += &format!(" {}/{model}", one.provider_id.as_deref().unwrap_or_default());
        line += &one.effort.as_ref().map(|effort| format!(" effort={effort}")).unwrap_or_default();
    }
    line + &failure(node.error.as_deref(), is_detailed)
}

pub fn execution(one: &Instance, is_detailed: bool) -> Vec<String> {
    let label = if one.label.is_empty() { String::new() } else { format!(" {}", json!(one.label)) };
    let thread = one.thread_id.map(|thread| format!(" thread={thread}")).unwrap_or_default();
    let error = failure(one.error.as_deref(), is_detailed);
    let mut lines = vec![format!("    {}{label} {}{thread}{error}", one.key, one.status.word())];
    let before = before(one);
    if !before.is_empty() {
        lines.push(format!("      previous attempts: {}", before.join(", ")));
    }
    if is_detailed {
        let said = one.output.clone().or_else(|| one.result.clone().map(Value::from));
        lines.extend(said.map(|said| format!("      {said}")));
        lines.extend(one.worktree.as_ref().map(|own| format!("      {}", own.line())));
    }
    lines
}

fn failure(error: Option<&str>, is_detailed: bool) -> String {
    let error = error.map(|error| if is_detailed { error.into() } else { short(error) });
    error.map(|error| format!(" error={}", json!(error))).unwrap_or_default()
}

pub fn short(error: &str) -> String {
    if error.chars().count() <= 160 { error.into() } else { error.chars().take(157).collect::<String>() + "..." }
}
