//! A step whose turn has come opens: it gets its executions, or ends without any.

use super::{
    advance::{are_passed, close, is_untouched, loop_of, turn_loop, values},
    reading::TASK,
    values::{self, clip, fill, holds, label},
};
use api::{
    Time,
    workflows::{Attempt, Instance, Run, StepStatus},
};
use serde_json::Value;

/// How many executions a run may have at most, however it is limited.
const EXECUTIONS: usize = 64;

/// Opens the steps whose turn has come. One that is skipped may be what another waited for.
pub fn open_next(run: &mut Run, now: Time) -> bool {
    let mut opened = false;
    for n in 0..run.nodes.len() {
        if is_untouched(&run.nodes[n]) && are_passed(run, &run.nodes[n].after) {
            if let Err((status, error)) = open(run, n, now) {
                run.nodes[n].started_at = Some(now);
                close(&mut run.nodes[n], status, error, now);
                turn_loop(run, n, now);
            }
            opened = true;
        }
    }
    opened
}

/// Makes the executions of a step, or says how it ended without any.
fn open(run: &mut Run, n: usize, now: Time) -> Result<(), (StepStatus, Option<String>)> {
    let mut values = Value::from(values(run));
    let failed = |error| Err((StepStatus::Failed, Some(error)));
    let step = &run.plan.steps[n];
    if step.when.as_ref().is_some_and(|when| !holds(when, &values)) {
        return Err((StepStatus::Skipped, None));
    }
    let items = match step.for_each.as_ref().map(|path| (path, values::at(&values, path))) {
        None => None,
        Some((_, Value::Array(items))) => Some(items),
        Some((path, other)) => return failed(format!("forEach: {path} is {}, not a list", described(&other))),
    };
    let count = items.as_ref().map_or(1, Vec::len);
    let used = run.nodes.iter().map(|node| node.instances.len() + node.spent.unwrap_or(0)).sum::<usize>();
    let most = run.limits.max_steps;
    if used + count > most {
        let what = if count == 1 { "execution" } else { "executions" };
        let narrow = if items.is_some() { " or narrow the list" } else { "" };
        return failed(format!(
            "{count} {what} would pass this run's limit of {most} ({used} used); raise limits.maxSteps up to \
             {EXECUTIONS}{narrow}"
        ));
    }
    if count == 0 {
        return Err((StepStatus::Done, None));
    }
    let mut instances = vec![];
    for (index, item) in items.as_ref().map_or(vec![(None, None)], |items| {
        items.iter().enumerate().map(|(index, item)| (Some(index), Some(item))).collect()
    }) {
        if let (Some(index), Some(item)) = (index, item) {
            (values["index"], values["item"]) = (index.into(), item.clone());
        }
        let task = fill(&step.task, &values);
        let size = task.chars().count();
        if size > TASK {
            return failed(format!(
                "the task is {size} characters once filled in; the limit is {TASK}. Pass a field rather than a whole \
                 output"
            ));
        }
        let mut instance = execution(run, n, index, items.as_deref().unwrap_or_default());
        instance.task = Some(task);
        instances.push(instance);
    }
    let node = &mut run.nodes[n];
    (node.instances, node.fresh_round) = (instances, None);
    (node.status, node.started_at, node.error) = (StepStatus::Running, Some(now), None);
    Ok(())
}

fn described(value: &Value) -> String {
    match value {
        Value::Null => "empty".into(),
        Value::String(text) => format!("the text {}", Value::from(clip(text, 40))),
        Value::Bool(value) => format!("the boolean {value}"),
        Value::Number(value) => format!("the number {value}"),
        Value::Array(_) | Value::Object(_) => "an object".into(),
    }
}

/// An execution that waits. In a loop it goes on in the conversation that had the same item the round before, if no
/// other item is like it.
fn execution(run: &Run, n: usize, index: Option<usize>, items: &[Value]) -> Instance {
    let (node, item) = (&run.nodes[n], index.map(|index| &items[index]));
    let identity = item.filter(|_| loop_of(run, &node.id).is_some()).map(Value::to_string);
    let before = node.previous.as_deref().unwrap_or_default();
    let same = match (&identity, index) {
        (_, None) => before.first(),
        (Some(_), Some(_)) if items.iter().filter(|other| Some(*other) == item).count() == 1 => {
            let mut same = before.iter().filter(|one| one.item_identity == identity);
            same.next().filter(|_| same.next().is_none())
        }
        _ => None,
    };
    let place = |index| format!("{}#{}", node.id, node.spent.unwrap_or(0) + index);
    let key = match (index, same) {
        (None, _) => node.id.clone(),
        (Some(_), Some(same)) => same.key.clone(),
        (Some(index), None) => place(index),
    };
    let mut new = Instance {
        key,
        index,
        label: item.map(label).unwrap_or_default(),
        item_identity: identity,
        previous_attempts: same.map(|same| same.previous_attempts.clone()).unwrap_or_default(),
        ..Instance::default()
    };
    match same {
        Some(same) if node.fresh_round == Some(true) => new.previous_attempts.extend(attempt(same)),
        Some(same) => {
            let Instance { thread_id, provider_id, account_id, model, effort, context_mode, .. } = same.clone();
            new = Instance { thread_id, provider_id, account_id, model, effort, context_mode, ..new };
        }
        None => {}
    }
    new
}

pub fn attempt(Instance { thread_id, started_at, finished_at, .. }: &Instance) -> Option<Attempt> {
    Some(Attempt { thread_id: (*thread_id)?, started_at: *started_at, finished_at: *finished_at })
}
