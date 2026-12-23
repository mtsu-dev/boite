//! The agents a conversation has without Boite: those its agent runs inside itself, as its calls tell of them, and
//! those its commands started, as their processes do.

use super::programs;
use crate::{
    background,
    error::Result,
    messages,
    processes::Trace,
    store::{Db, Document},
    words,
};
use api::{
    ThreadId, Time, TurnId,
    messages::{NativeStatus, NativeUpdate, Tool, ToolStatus},
    resources::ProcessRecord,
    team::{Native, NativeSource},
    threads::BackgroundKind,
    turns::{Turn, TurnStatus},
};
use serde_json::Value;

/// How much of a task and of an answer is kept, in characters.
const MOST: usize = 4000;

pub fn all(db: &Db, thread: ThreadId) -> Result<Vec<Native>> {
    let mut known: Vec<Native> = vec![];
    for (turn, call) in messages::native_calls(db, thread)? {
        let turn = db.get::<Turn>(turn)?;
        let is_over = !matches!(turn.status, TurnStatus::Queued | TurnStatus::Running);
        let started_at = call.started_at.or(turn.started_at).unwrap_or(turn.queued_at);
        for told in told(&call, turn.id) {
            follow(&mut known, told, &call.tool_id, started_at, is_over);
        }
    }
    let calls = known.len();
    for task in background::running(db, thread)?.into_iter().map(|record| record.task) {
        if task.kind == BackgroundKind::Agent {
            let launch = launch(&known[..calls], task.tool_id.as_deref(), task.started_at);
            let id = launch.map_or(task.id, |at| known[at].told.id.clone());
            let told =
                NativeUpdate { id, name: None, task: None, model: None, status: NativeStatus::Running, result: None };
            let tool_id = task.tool_id.unwrap_or_else(|| told.id.clone());
            let one = follow(&mut known, told, &tool_id, task.started_at, false);
            one.told.name.get_or_insert(task.description);
        }
    }
    known.extend(processes(&Trace::of(db, thread)?.0));
    Ok(known)
}

/// Adds what is told of an agent to what was known of it.
fn follow<'a>(
    known: &'a mut Vec<Native>,
    told: NativeUpdate,
    tool_id: &str,
    started_at: Time,
    is_over: bool,
) -> &'a mut Native {
    let at = known.iter().position(|one| one.told.id == told.id).unwrap_or_else(|| {
        let (tool_id, told) = (tool_id.into(), told.clone());
        known.push(Native { told, tool_id, started_at, source: None, effort: None, finished_at: None });
        known.len() - 1
    });
    let one = &mut known[at];
    // One that goes on has not answered yet, whatever it said before.
    let before = one.told.result.take().filter(|_| told.status != NativeStatus::Running || is_over);
    one.told = NativeUpdate {
        name: told.name.or(one.told.name.take()),
        task: told.task.or(one.told.task.take()),
        model: told.model.or(one.told.model.take()),
        result: told.result.or(before),
        // Its agent stopped telling of it.
        status: if told.status == NativeStatus::Running && is_over { NativeStatus::Unknown } else { told.status },
        id: told.id,
    };
    one
}

/// The last call of that id before the task began, if it started one agent alone.
fn launch(known: &[Native], tool: Option<&str>, before: Time) -> Option<usize> {
    let mut calls = known.iter().enumerate().filter(|(_, one)| Some(&*one.tool_id) == tool && one.started_at <= before);
    let latest = calls.clone().map(|(_, one)| one.started_at).max()?;
    let mut latest = calls.by_ref().filter(|(_, one)| one.started_at == latest);
    latest.next().filter(|_| latest.next().is_none()).map(|(at, _)| at)
}

/// What a call tells of the agents inside: what the agent itself says of them, else what it asked of them.
fn told(call: &Tool, turn: TurnId) -> Vec<NativeUpdate> {
    if let Some(told) = &call.native_agents {
        return told.clone();
    }
    let input = &call.input;
    let tasks = match (&input["tasks"], &input["chain"]) {
        (Value::Array(tasks), _) | (_, Value::Array(tasks)) => tasks.as_slice(),
        _ => std::slice::from_ref(input),
    };
    let is_alone = tasks.len() == 1;
    let status = match call.status {
        // A launch says nothing of how the work goes, and a group nothing of each.
        _ if !is_alone || input["run_in_background"] == true => NativeStatus::Unknown,
        ToolStatus::Error | ToolStatus::Denied => NativeStatus::Error,
        ToolStatus::Done => NativeStatus::Done,
        ToolStatus::Running => NativeStatus::Running,
    };
    let told = |(at, task): (usize, &Value)| {
        let first = |names: &[&str]| names.iter().find_map(|name| text(&task[name]));
        // A list of things to do has tools of these names too, that give no agent a brief.
        let brief = first(&["prompt", "task", "objective"])?;
        let id = if is_alone { call.tool_id.clone() } else { format!("{}:{at}", call.tool_id) };
        Some(NativeUpdate {
            id: format!("{turn}:{id}"),
            name: first(&["description", "agent", "subagent_type", "role"]),
            task: Some(brief),
            model: first(&["model"]),
            status,
            result: call
                .output
                .as_ref()
                .filter(|output| is_alone && !output.is_empty())
                .map(|it| words::start(it, MOST)),
        })
    };
    tasks.iter().enumerate().filter_map(told).collect()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.trim().is_empty()).map(|text| words::start(text, MOST))
}

/// The agents among the processes of a conversation. Its own agent is none of them, nor what one of them starts.
fn processes(records: &[ProcessRecord]) -> Vec<Native> {
    let told = |record: &ProcessRecord| {
        let program = programs::read(record)?;
        let parent = records.iter().find(|parent| Some(parent.pid) == record.parent_pid)?;
        let was_there =
            parent.started_at <= record.started_at && parent.exited_at.is_none_or(|at| at >= record.started_at);
        if !was_there || programs::read(parent).is_some() {
            return None;
        }
        let status = match (record.exited_at, record.exit_code) {
            (None, _) => NativeStatus::Running,
            (Some(_), Some(0)) => NativeStatus::Done,
            (Some(_), None) => NativeStatus::Unknown,
            (Some(_), Some(_)) => NativeStatus::Error,
        };
        let id = format!("process:{}:{}:{}", record.thread_id, record.pid, record.started_at.0);
        let (name, model) = (Some(program.name.into()), program.model);
        Some(Native {
            tool_id: id.clone(),
            told: NativeUpdate { id, name, task: None, model, status, result: None },
            started_at: record.started_at,
            source: Some(NativeSource::Process),
            effort: program.effort,
            finished_at: record.exited_at,
        })
    };
    records.iter().filter_map(told).collect()
}
