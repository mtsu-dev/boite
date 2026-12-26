//! What a person or an agent does to a run on its way: stops and starts it, or changes what has not begun.

use super::{
    advance::{self, holds_back, is_open, is_untouched, loop_of},
    change, find,
    graph::{body, link, links},
    plan,
};
use crate::{
    Caller,
    error::{Error, Result, refuse},
    store::{Db, Tx},
    team,
};
use api::{
    ThreadId,
    team::PauseOrigin,
    workflows::{Action, ControlParams, LaunchedBy, Node, Run, RunStatus, Step, StepStatus},
};
use serde_json::Value;

/// Why a step was skipped when its condition is not the reason.
const SKIPPED: &str = "Skipped on request";

/// A run that the caller may change.
pub fn own(db: &Db, caller: Caller, asked: &str, thread: ThreadId) -> Result<Run> {
    let Some(run) = find(db, asked)? else {
        return Err(Error::Invalid(format!(
            "runId: no workflow run {asked}; boite workflow list shows this thread's runs"
        )));
    };
    if run.root_thread_id != thread {
        refuse!("runId belongs to another thread; only the thread that started a run controls it");
    }
    if caller.is_agent() && run.launched_by != LaunchedBy::Agent {
        refuse!("the user started this run; an agent changes only the runs it started");
    }
    Ok(run)
}

pub fn control(tx: &mut Tx, asked: &ControlParams) -> Result<()> {
    let mut run = own(tx, tx.caller, &asked.run_id, asked.thread_id)?;
    let (now, status, is_guest) = (tx.now, run.status.word(), tx.caller.is_guest());
    let step = asked.step_id.as_deref();
    match asked.action {
        Action::Pause => {
            if run.status != RunStatus::Running {
                refuse!(
                    { "says": "run-not-running", "status": status.to_string() },
                    "the run is {status}, not running"
                );
            }
            let by = if tx.caller.is_agent() { PauseOrigin::Agent } else { PauseOrigin::Owner };
            advance::pause(&mut run, by, now, None);
        }
        Action::Resume => {
            if run.status != RunStatus::Paused {
                refuse!({ "says": "run-not-paused", "status": status.to_string() }, "the run is {status}, not paused");
            }
            return resume(tx, run);
        }
        Action::Stop => {
            if !is_open(&run) {
                refuse!({ "says": "run-over", "status": status.to_string() }, "the run is {status} already");
            }
            return super::stop_run(tx, run, advance::STOPPED);
        }
        Action::Retry => {
            if is_guest {
                refuse!("retrying a workflow step is an owner action");
            }
            if run.status == RunStatus::Done {
                refuse!({ "says": "run-finished" }, "the run finished; start it again instead");
            }
            step.map(|step| place(&run, step, "stepId")).transpose()?;
            refuse_held(tx, &run)?;
            if !advance::retry(&mut run, step) {
                refuse!({ "says": "run-no-retry" }, "there is no failed or stopped execution to retry");
            }
            return resume(tx, run);
        }
        Action::Continue => {
            if is_guest {
                refuse!("continuing a workflow past a checkpoint is an owner action");
            }
            go_past(&mut run, step)?;
        }
        Action::Skip => {
            let Some(step) = step else { return Err(Error::Invalid("stepId: name the step to skip".into())) };
            let n = unstarted(&run, step, "stepId")?;
            // It would let past what the checkpoint holds.
            if is_guest && run.plan.steps[n].checkpoint {
                refuse!("skipping a checkpoint is an owner action");
            }
            let node = &mut run.nodes[n];
            (node.status, node.error) = (StepStatus::Skipped, Some(SKIPPED.into()));
            (node.started_at, node.finished_at) = (Some(now), Some(now));
        }
    }
    change(tx, run)
}

/// Has a run go on, and with it the team its steps are of.
pub fn resume(tx: &mut Tx, run: Run) -> Result<()> {
    refuse_held(tx, &run)?;
    let (id, root) = (run.id, run.root_thread_id);
    let steps = advance::executions(&run).filter_map(|one| one.thread_id).collect::<Vec<_>>();
    // Each of them that goes on says so to its run.
    tx.put(&run)?;
    team::resume_steps(tx, root, &steps)?;
    let mut run = tx.get::<Run>(id)?;
    advance::go_on(&mut run);
    change(tx, run)?;
    team::let_read(tx, root)
}

fn refuse_held(tx: &Tx, run: &Run) -> Result<()> {
    if run.status != RunStatus::Paused {
        return Ok(());
    }
    if tx.caller.is_guest() {
        refuse!("resuming a workflow is an owner action");
    }
    if !tx.caller.is_agent() {
        return Ok(());
    }
    let why = match run.paused_by.unwrap_or(PauseOrigin::Owner) {
        PauseOrigin::Agent | PauseOrigin::Restart => return Ok(()),
        PauseOrigin::Stop => "the owner stopped this conversation; once they write to it again, you may resume",
        PauseOrigin::Owner => "the owner paused this run; once they write to the conversation again, you may resume it",
    };
    if !team::wrote_since(tx, run.root_thread_id, run.paused_at)? {
        refuse!("{why}");
    }
    Ok(())
}

fn place(run: &Run, id: &str, field: &str) -> Result<usize> {
    let place = run.nodes.iter().position(|node| node.id == id);
    place.ok_or_else(|| Error::Invalid(format!("{field}: no step {id} in this run")))
}

/// Lets the steps after a checkpoint start: this one, which may not have ended yet, or all that hold any back.
fn go_past(run: &mut Run, step: Option<&str>) -> Result<()> {
    if !is_open(run) {
        refuse!(
            { "says": "run-no-continue", "status": run.status.word().to_string() },
            "the run is {}; only a running or paused run continues",
            run.status.word()
        );
    }
    let Some(step) = step else {
        let held = (0..run.nodes.len()).filter(|n| holds_back(run, *n)).collect::<Vec<_>>();
        if held.is_empty() {
            refuse!({ "says": "run-unheld" }, "no checkpoint holds this run");
        }
        held.into_iter().for_each(|n| run.nodes[n].continued = Some(true));
        return Ok(());
    };
    let n = place(run, step, "stepId")?;
    let node = &mut run.nodes[n];
    if !run.plan.steps[n].checkpoint {
        refuse!("step {step} is not a checkpoint");
    }
    if node.continued == Some(true) {
        refuse!({ "says": "step-continued", "step": step }, "step {step} was continued already");
    }
    match node.status {
        StepStatus::Waiting | StepStatus::Running | StepStatus::Done => node.continued = Some(true),
        StepStatus::Failed | StepStatus::Skipped | StepStatus::Stopped => {
            refuse!(
                { "says": "step-retry", "step": step, "status": node.status.word().to_string() },
                "step {step} is {}; retry it first",
                node.status.word()
            )
        }
    }
    Ok(())
}

/// The place of a step that can still change.
fn unstarted(run: &Run, id: &str, field: &str) -> Result<usize> {
    let n = place(run, id, field)?;
    if !is_open(run) {
        refuse!(
            { "says": "run-no-change", "status": run.status.word().to_string() },
            "the run is {}; only a running or paused run changes",
            run.status.word()
        );
    }
    let node = &run.nodes[n];
    if !is_untouched(node) {
        let status = if node.status == StepStatus::Waiting { "starting" } else { node.status.word() };
        refuse!(
            { "says": "step-started", "id": id, "status": status.to_string() },
            "step {id} is {status}; only a step that has not started changes"
        );
    }
    if let Some(closing) = loop_of(run, id) {
        refuse!(
            { "says": "step-loop", "id": id, "loop": closing.id },
            "step {id} runs in the loop of {}; the steps of a loop stay as planned",
            closing.id
        );
    }
    Ok(n)
}

/// A step of a run with these fields in place of its own, and what it waits for then. `null` takes one away.
pub fn edited(run: &Run, fields: &Value, profiles: &[String]) -> Result<(usize, Step, Vec<String>)> {
    let invalid = |why: &str| Error::Invalid(why.into());
    let id = fields.get("id").and_then(Value::as_str).ok_or_else(|| invalid("step.id: name the step to change"))?;
    let n = unstarted(run, id, "step.id")?;
    if fields.get("repeat").is_some_and(|repeat| !repeat.is_null()) {
        return Err(invalid("step.repeat: a loop is added with extend, with every step it runs again"));
    }
    let mut step = api::to_value(&run.plan.steps[n])?;
    for (field, value) in fields.as_object().into_iter().flatten() {
        step[field] = value.clone();
    }
    if let Some(step) = step.as_object_mut() {
        step.retain(|_, value| !value.is_null());
    }
    let mut graph = links(run);
    graph.remove(n);
    let checked = plan::check_steps(Some(&Value::from(vec![step])), profiles, &graph, "step");
    let (step, after) = checked.map_err(|why| invalid(&why.replace("step[0]", "step")))?.remove(0);
    // What it waits for now could make it one of those that a loop runs again.
    graph.push(link(&step, &after));
    let closing = graph.iter().find(|link| link.from.is_some_and(|from| body(&graph, from, link.id).contains(id)));
    if let Some(closing) = closing {
        return Err(invalid(&format!(
            "step: {id} would run again in the loop of {}; the steps of a loop stay as planned",
            closing.id
        )));
    }
    Ok((n, step, after))
}

pub fn node(step: &Step, after: Vec<String>) -> Node {
    Node {
        id: step.id.clone(),
        title: step.title.clone().unwrap_or_else(|| step.id.clone()),
        profile_id: step.profile.clone(),
        after,
        for_each: step.for_each.clone(),
        ..Node::default()
    }
}
