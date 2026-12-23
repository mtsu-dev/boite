//! The agents that the agent of a conversation starts by itself, as its calls, its background work and its
//! [programs] tell of them.

pub mod programs;

use super::changed;
use crate::{
    background,
    error::Result,
    messages,
    store::{Db, Tx},
    words::start,
};
use api::{
    ThreadId, Time, TurnId,
    messages::{Part, Tool, ToolStatus},
    team::{Native, NativeAgent, NativeStatus},
    threads::{BackgroundKind, BackgroundTask},
};
use serde_json::Value;

/// The names of the calls that start one, and of those that say so themselves.
const CALLS: &str =
    "(json_type(head, '$.nativeAgents') = 'array' OR lower(head ->> 'name') IN ('agent', 'task', 'subagent'))";
const NAMES: [&str; 3] = ["agent", "task", "subagent"];
/// The longest text that is told of one.
const LONGEST: usize = 4000;

pub fn of(db: &Db, thread: ThreadId) -> Result<Vec<NativeAgent>> {
    let mut agents = vec![];
    let sql = format!(
        "SELECT head, body, turn, messages.data ->> 'createdAt', status IN ('done', 'error', 'stopped')
         FROM messages JOIN parts ON message = messages.seq JOIN turns ON turns.id = turn
         WHERE messages.thread = ?1 AND head ->> 'type' = 'tool' AND {CALLS} ORDER BY messages.seq, idx"
    );
    let calls = db.all(&sql, [thread], |row| {
        let part = (row.get::<_, String>(0)?, row.get::<_, Option<Vec<u8>>>(1)?);
        Ok((part, row.get::<_, TurnId>(2)?, row.get::<_, Time>(3)?, row.get::<_, bool>(4)?))
    })?;
    for ((head, body), turn, at, is_over) in calls {
        add(&mut agents, &messages::unpack(&head, body)?, turn, at, is_over);
    }
    let left = background::running(db, thread)?;
    for task in left.iter().map(|record| &record.task).filter(|task| task.kind == BackgroundKind::Agent) {
        works_on(&mut agents, task);
    }
    agents.extend(programs::of(db, thread)?);
    Ok(agents)
}

/// A part of a conversation was written: whoever looks at its agents looks again when it is one.
pub fn told(tx: &mut Tx, thread: ThreadId, part: &Part) {
    if let Part::Tool(tool) = part
        && !said(tool).is_empty()
    {
        changed(tx, thread);
    }
}

/// A turn ended, and with it what is known of the agents that it started.
pub fn turn_over(tx: &mut Tx, thread: ThreadId, turn: TurnId) -> Result<()> {
    let sql = format!(
        "SELECT 1 FROM messages JOIN parts ON message = messages.seq
         WHERE messages.turn = ?1 AND head ->> 'type' = 'tool' AND {CALLS} LIMIT 1"
    );
    if tx.one::<i64>(&sql, [turn])?.is_some() {
        changed(tx, thread);
    }
    Ok(())
}

/// What a call says of the agents it starts.
fn said(tool: &Tool) -> Vec<Native> {
    if let Some(natives) = &tool.native_agents {
        return natives.clone();
    }
    if !NAMES.contains(&&*tool.name.to_lowercase()) {
        return vec![];
    }
    let (input, whole) = (&tool.input, std::slice::from_ref(&tool.input));
    let tasks = input["tasks"].as_array().or_else(|| input["chain"].as_array()).map_or(whole, Vec::as_slice);
    let is_one = tasks.len() == 1;
    let status = match tool.status {
        _ if !is_one || input["run_in_background"] == true => NativeStatus::Unknown,
        ToolStatus::Error | ToolStatus::Denied => NativeStatus::Error,
        ToolStatus::Done => NativeStatus::Done,
        ToolStatus::Running => NativeStatus::Running,
    };
    let native = |(index, task): (usize, &Value)| {
        let first = |names: &[&str]| {
            let told = names.iter().filter_map(|name| task[*name].as_str()).find(|text| !text.trim().is_empty());
            told.map(|text| start(text, LONGEST))
        };
        Some(Native {
            id: if is_one { tool.tool_id.clone() } else { format!("{}:{index}", tool.tool_id) },
            name: first(&["description", "agent", "subagent_type", "role"]),
            // A list of things to do, or a call that has only a title, starts nobody.
            task: Some(first(&["prompt", "task", "objective"])?),
            model: first(&["model"]),
            status,
            result: tool.output.as_deref().filter(|text| is_one && !text.is_empty()).map(|text| start(text, LONGEST)),
        })
    };
    tasks.iter().enumerate().filter_map(native).collect()
}

/// An agent that names itself is the same one in every turn. The others are those of one call.
fn add(agents: &mut Vec<NativeAgent>, tool: &Tool, turn: TurnId, at: Time, is_over: bool) {
    for mut told in said(tool) {
        if tool.native_agents.is_none() {
            told.id = format!("{turn}:{}", told.id);
        }
        if told.status == NativeStatus::Running && is_over {
            told.status = NativeStatus::Unknown;
        }
        let is_at_work = told.status == NativeStatus::Running;
        let Some(known) = agents.iter_mut().find(|known| known.told.id == told.id) else {
            let started_at = tool.started_at.unwrap_or(at);
            agents.push(by_call(told, tool.tool_id.clone(), started_at));
            continue;
        };
        let before = &mut known.told;
        before.status = told.status;
        before.name = told.name.or(before.name.take());
        before.task = told.task.or(before.task.take());
        before.model = told.model.or(before.model.take());
        before.result = told.result.or(before.result.take().filter(|_| !is_at_work));
    }
}

/// An agent that works on after its turn is the last one its call started, or one that no call tells of.
fn works_on(agents: &mut Vec<NativeAgent>, task: &BackgroundTask) {
    let started =
        |agent: &NativeAgent| Some(&agent.tool_id) == task.tool_id.as_ref() && agent.started_at <= task.started_at;
    let last = agents.iter().filter(|agent| started(agent)).map(|agent| agent.started_at).max();
    let mut found = agents.iter_mut().filter(|agent| started(agent) && Some(agent.started_at) == last);
    if let (Some(NativeAgent { told, .. }), None) = (found.next(), found.next()) {
        (told.status, told.result) = (NativeStatus::Running, None);
        told.name.get_or_insert_with(|| task.description.clone());
        return;
    }
    let told = Native {
        id: task.id.clone(),
        name: Some(task.description.clone()),
        task: None,
        model: None,
        status: NativeStatus::Running,
        result: None,
    };
    let tool_id = task.tool_id.clone().unwrap_or_else(|| task.id.clone());
    agents.push(by_call(told, tool_id, task.started_at));
}

fn by_call(told: Native, tool_id: String, started_at: Time) -> NativeAgent {
    NativeAgent { told, tool_id, started_at, source: None, effort: None, finished_at: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(id: &str, name: &str, input: Value, status: ToolStatus) -> Tool {
        Tool { tool_id: id.into(), name: name.into(), input, status, ..Tool::default() }
    }

    fn brief(agents: &[NativeAgent]) -> Vec<(Option<&str>, NativeStatus)> {
        agents.iter().map(|agent| (agent.told.name.as_deref(), agent.told.status)).collect()
    }

    #[test]
    fn only_calls_that_give_work_start_an_agent() {
        let mut agents = vec![];
        let (turn, next) = (TurnId::new(), TurnId::new());
        let work = json!({ "description": "reviewer", "prompt": "Review the parser" });
        add(&mut agents, &call("a", "Task", work.clone(), ToolStatus::Running), turn, Time(1), false);
        let checked = Tool { output: Some("Checked".into()), ..call("a", "Task", work.clone(), ToolStatus::Done) };
        add(&mut agents, &checked, turn, Time(1), true);
        assert_eq!(brief(&agents), [(Some("reviewer"), NativeStatus::Done)]);
        assert_eq!((agents[0].told.result.as_deref(), &*agents[0].tool_id), (Some("Checked"), "a"));

        // The same name in another turn is another one, and one whose turn ended without it may still work.
        add(&mut agents, &call("a", "Task", work.clone(), ToolStatus::Running), next, Time(5), true);
        add(&mut agents, &call("b", "task", json!({ "title": "To do" }), ToolStatus::Done), next, Time(5), true);
        add(&mut agents, &call("c", "Bash", work, ToolStatus::Done), next, Time(5), true);
        assert_eq!(brief(&agents)[1..], [(Some("reviewer"), NativeStatus::Unknown)]);

        let many = json!({ "tasks": [{ "agent": "one", "task": "Read" }, { "agent": "two", "task": "Write" }] });
        let mut agents = vec![];
        add(&mut agents, &call("d", "subagent", many, ToolStatus::Done), turn, Time(1), true);
        assert_eq!(brief(&agents), [(Some("one"), NativeStatus::Unknown), (Some("two"), NativeStatus::Unknown)]);
    }

    #[test]
    fn an_agent_left_running_is_the_last_that_its_call_started() {
        let work = json!({ "description": "reviewer", "prompt": "Review", "run_in_background": true });
        let mut agents = vec![];
        for (turn, at) in [(TurnId::new(), Time(1)), (TurnId::new(), Time(5))] {
            add(&mut agents, &call("a", "Agent", work.clone(), ToolStatus::Done), turn, at, true);
        }
        let mut task = BackgroundTask {
            id: "left".into(),
            kind: BackgroundKind::Agent,
            description: "It reviews".into(),
            tool_id: Some("a".into()),
            started_at: Time(6),
        };
        works_on(&mut agents, &task);
        assert_eq!(
            brief(&agents),
            [(Some("reviewer"), NativeStatus::Unknown), (Some("reviewer"), NativeStatus::Running)]
        );
        task.tool_id = None;
        works_on(&mut agents, &task);
        assert_eq!((brief(&agents)[2], &*agents[2].tool_id), ((Some("It reviews"), NativeStatus::Running), "left"));
    }
}
