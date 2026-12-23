//! The agents that an agent starts by its own means: those its calls tell of, those of them it left running, and
//! those that are [programs](super::programs) of their own.

use super::programs;
use crate::{background, error::Result, messages::unpack, processes, store::Db, turns::Run};
use api::{
    ThreadId, Time, TurnId,
    messages::{Tool, ToolStatus},
    team::{NativeAgent, NativeStatus, NativeUpdate},
    threads::{BackgroundKind, BackgroundTask},
    turns::TurnStatus,
};
use serde_json::Value;
use std::slice::from_ref;

/// The calls of a conversation that started agents, as `store/natives.sql` has them.
const CALLS: &str = "SELECT head, body, messages.data ->> 'createdAt', turn, status
    FROM messages JOIN parts ON message = messages.seq JOIN turns ON turns.id = turn
    WHERE messages.thread = ?1 AND substr(head, 1, 14) = '{\"type\":\"tool\"'
      AND (head -> 'nativeAgents' IS NOT NULL OR lower(head ->> 'name') IN ('agent', 'task', 'subagent'))
    ORDER BY messages.seq, idx";
/// How much is shown of what an agent was asked, and of what it answered.
const SHOWN: usize = 4000;

pub fn all(db: &Db, thread: ThreadId) -> Result<Vec<NativeAgent>> {
    let found =
        db.all(CALLS, [thread], |row| Ok(((row.get(0)?, row.get(1)?), row.get(2)?, row.get(3)?, row.get(4)?)))?;
    let read = |((head, body), at, turn, status): ((String, Option<Vec<u8>>), i64, TurnId, String)| {
        let status = serde_json::from_value::<TurnStatus>(status.into())?;
        let is_over = !matches!(status, TurnStatus::Queued | TurnStatus::Running);
        Ok(Call { tool: unpack::<Tool>(&head, body)?, at: Time(at), turn, is_over })
    };
    let calls = found.into_iter().map(read).collect::<Result<Vec<_>>>()?;
    let left = background::running(db, thread)?.into_iter().map(|record| record.task);
    let mut agents = told(calls, left);
    let is_there = db.find::<Run>(thread)?.is_some();
    agents.extend(programs::agents(&processes::known(db, thread)?, is_there));
    Ok(agents)
}

struct Call {
    tool: Tool,
    /// When its message began.
    at: Time,
    turn: TurnId,
    /// Whether the turn is.
    is_over: bool,
}

/// Those that calls tell of. An agent names some of them the same from one turn to the next. The name of another is
/// that of its call, which can come again in another turn.
fn told(calls: Vec<Call>, left: impl Iterator<Item = BackgroundTask>) -> Vec<NativeAgent> {
    let mut agents: Vec<NativeAgent> = vec![];
    for Call { tool, at, turn, is_over } in calls {
        let (is_named, tool_id, started_at) =
            (tool.native_agents.is_some(), tool.tool_id.clone(), tool.started_at.unwrap_or(at));
        for mut update in updates(tool) {
            if !is_named {
                update.id = format!("{turn}:{}", update.id);
            }
            // Nobody said how it ended.
            if update.status == NativeStatus::Running && is_over {
                update.status = NativeStatus::Unknown;
            }
            match agents.iter_mut().find(|agent| agent.about.id == update.id) {
                Some(agent) => merge(&mut agent.about, update),
                None => agents.push(started(update, tool_id.clone(), started_at)),
            }
        }
    }
    let launched = agents.len();
    for task in left.filter(|task| task.kind == BackgroundKind::Agent) {
        let is_its =
            |agent: &NativeAgent| Some(&agent.tool_id) == task.tool_id.as_ref() && agent.started_at <= task.started_at;
        let its = (0..launched).filter(|at| is_its(&agents[*at])).collect::<Vec<_>>();
        let latest = its.iter().map(|at| agents[*at].started_at).max();
        let mut its = its.into_iter().filter(|at| Some(agents[*at].started_at) == latest);
        // Of several that one call started, nobody knows which of them is left.
        if let (Some(at), None) = (its.next(), its.next()) {
            let about = &mut agents[at].about;
            (about.status, about.result) = (NativeStatus::Running, None);
            about.name.get_or_insert(task.description);
            continue;
        }
        let about = NativeUpdate {
            id: task.id.clone(),
            name: Some(task.description),
            task: None,
            model: None,
            status: NativeStatus::Running,
            result: None,
        };
        agents.push(started(about, task.tool_id.unwrap_or(task.id), task.started_at));
    }
    agents
}

fn started(about: NativeUpdate, tool_id: String, started_at: Time) -> NativeAgent {
    NativeAgent { about, tool_id, started_at, source: None, effort: None, finished_at: None }
}

/// What is known of an agent, once a later call says more. One that works again has no answer yet.
fn merge(known: &mut NativeUpdate, NativeUpdate { name, task, model, status, result, .. }: NativeUpdate) {
    let before = known.result.take().filter(|_| status != NativeStatus::Running);
    known.name = name.or(known.name.take());
    known.task = task.or(known.task.take());
    known.model = model.or(known.model.take());
    (known.status, known.result) = (status, result.or(before));
}

/// What a call says of the agents it started: in so many words, or by its input. A list of things to do has neither.
fn updates(tool: Tool) -> Vec<NativeUpdate> {
    if let Some(updates) = tool.native_agents {
        return updates;
    }
    let input = &tool.input;
    let tasks = input["tasks"].as_array().or_else(|| input["chain"].as_array());
    let tasks = tasks.map_or(from_ref(input), Vec::as_slice);
    let status = match tool.status {
        // How the call ended says nothing of any of them.
        _ if tasks.len() > 1 || input["run_in_background"] == true => NativeStatus::Unknown,
        ToolStatus::Error | ToolStatus::Denied => NativeStatus::Error,
        ToolStatus::Done => NativeStatus::Done,
        ToolStatus::Running => NativeStatus::Running,
    };
    let result = tool.output.filter(|output| tasks.len() == 1 && !output.is_empty());
    let result = result.map(|output| output.chars().take(SHOWN).collect::<String>());
    let update = |(index, task): (usize, &Value)| {
        let text = |name: &str| {
            let text = task[name].as_str().filter(|text| !text.trim().is_empty())?;
            Some(text.chars().take(SHOWN).collect::<String>())
        };
        Some(NativeUpdate {
            id: if tasks.len() == 1 { tool.tool_id.clone() } else { format!("{}:{index}", tool.tool_id) },
            name: ["description", "agent", "subagent_type", "role"].into_iter().find_map(text),
            task: Some(["prompt", "task", "objective"].into_iter().find_map(text)?),
            model: text("model"),
            status,
            result: result.clone(),
        })
    };
    tasks.iter().enumerate().filter_map(update).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use {NativeStatus::*, ToolStatus as Card};

    fn call(id: &str, input: Value, status: Card, at: i64, turn: TurnId) -> Call {
        let tool = Tool { tool_id: id.into(), name: "Task".into(), input, status, ..Tool::default() };
        Call { tool, at: Time(at), turn, is_over: true }
    }

    fn named(id: &str, status: NativeStatus, result: Option<&str>) -> NativeUpdate {
        let result = result.map(Into::into);
        NativeUpdate { id: id.into(), name: None, task: None, model: None, status, result }
    }

    fn left(id: &str, call: &str, at: i64) -> BackgroundTask {
        let (id, tool_id, started_at) = (id.into(), Some(call.into()), Time(at));
        BackgroundTask { id, kind: BackgroundKind::Agent, description: "Review".into(), tool_id, started_at }
    }

    fn shown(agents: &[NativeAgent]) -> Vec<(Option<&str>, NativeStatus, Option<&str>)> {
        agents.iter().map(|it| (it.about.task.as_deref(), it.about.status, it.about.result.as_deref())).collect()
    }

    #[test]
    fn a_call_tells_of_the_agents_it_started() {
        let turn = TurnId::new();
        let of = |input, status| updates(call("a", input, status, 1, turn).tool);
        assert!(of(json!({ "title": "Review", "status": "pending" }), Card::Done).is_empty());
        assert!(of(json!("Review"), Card::Done).is_empty());
        assert_eq!(of(json!({ "prompt": "Check", "run_in_background": true }), Card::Done)[0].status, Unknown);
        assert_eq!(of(json!({ "objective": "Check" }), Card::Denied)[0].status, Error);
        let several =
            json!({ "tasks": [{ "agent": "reviewer", "task": "Check" }, { "agent": "writer", "task": "Say" }] });
        let several: Vec<_> =
            of(several, Card::Error).into_iter().map(|it| (it.id, it.name.unwrap(), it.status)).collect();
        assert_eq!(several, [("a:0".into(), "reviewer".into(), Unknown), ("a:1".into(), "writer".into(), Unknown)]);
        let mut long = call("a", json!({ "prompt": "x".repeat(5000) }), Card::Done, 1, turn).tool;
        long.output = Some("y".repeat(5000));
        let long = updates(long).remove(0);
        assert_eq!((long.task.unwrap().len(), long.result.unwrap().len()), (SHOWN, SHOWN));
    }

    #[test]
    fn what_an_agent_names_is_one_from_turn_to_turn() {
        let says = |updates: Vec<NativeUpdate>, is_over| {
            let mut call = call("a", Value::Null, Card::Done, 1, TurnId::new());
            call.tool.native_agents = Some(updates);
            Call { is_over, ..call }
        };
        let first = NativeUpdate { task: Some("Check".into()), ..named("x", Running, None) };
        let calls = vec![says(vec![first], true), says(vec![named("x", Done, Some("Fine"))], true)];
        assert_eq!(shown(&told(calls, [].into_iter())), [(Some("Check"), Done, Some("Fine"))]);
        let calls =
            vec![says(vec![named("x", Done, Some("Fine"))], true), says(vec![named("x", Running, None)], false)];
        assert_eq!(shown(&told(calls, [].into_iter())), [(None, Running, None)]);
        let calls = vec![says(vec![named("x", Running, None)], true), says(vec![], true)];
        assert_eq!(shown(&told(calls, [].into_iter())), [(None, Unknown, None)]);
    }

    #[test]
    fn what_is_left_running_is_the_agent_its_call_started() {
        let (one, two) = (TurnId::new(), TurnId::new());
        let calls = || {
            let first = json!({ "prompt": "First", "run_in_background": true });
            vec![call("a", first, Card::Done, 1, one), call("a", json!({ "prompt": "Second" }), Card::Done, 3, two)]
        };
        let states = |at| {
            let agents = told(calls(), [left("task", "a", at)].into_iter());
            agents.iter().map(|agent| agent.about.status).collect::<Vec<_>>()
        };
        assert_eq!((states(2), states(4)), (vec![Running, Done], vec![Unknown, Running]));
        let group = json!({ "tasks": [{ "task": "Check" }, { "task": "Say" }], "run_in_background": true });
        let agents = told(vec![call("a", group, Card::Done, 1, one)], [left("task", "a", 2)].into_iter());
        assert_eq!(
            shown(&agents),
            [(Some("Check"), Unknown, None), (Some("Say"), Unknown, None), (None, Running, None)]
        );
        assert_eq!((&*agents[2].about.id, agents[2].about.name.as_deref()), ("task", Some("Review")));
    }

    #[test]
    fn the_calls_are_found_without_reading_the_others() {
        let plan = Db::empty().all(&format!("EXPLAIN QUERY PLAN {CALLS}"), [""], |row| row.get::<_, String>(3));
        assert!(plan.unwrap().iter().any(|step| step.contains("parts_natives")));
    }
}
