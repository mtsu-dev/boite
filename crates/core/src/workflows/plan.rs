//! A plan, checked whole before anything of it starts: a refusal names the field and what it should have been.

use super::{
    graph::{Link, check_loops, cycle, link},
    reading::{Reading, words},
    values::is_name,
};
use api::workflows::{Limits, Plan, Step};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// What was wrong, for whoever wrote the plan.
pub type Checked<T> = Result<T, String>;

/// How many steps a run can have.
const STEPS: usize = 32;
const DEFAULTS: Limits = Limits { max_concurrent: 3, max_steps: 24 };
const MOST: Limits = Limits { max_concurrent: 8, max_steps: 64 };
pub const NAME: usize = 80;

const FIELDS: [&str; 18] = [
    "id",
    "task",
    "title",
    "after",
    "forEach",
    "when",
    "output",
    "repeat",
    "checkpoint",
    "milestone",
    "model",
    "effort",
    "profile",
    "context",
    "worktree",
    "machine",
    "project",
    "compute",
];

macro_rules! wrong {
    ($($text:tt)+) => { return Err(format!($($text)+)) };
}

pub(super) use wrong;

/// A plan, what each of its steps waits for, and its limits.
pub fn check(plan: &Value, profiles: &[String]) -> Checked<(Plan, Vec<Vec<String>>, Limits)> {
    let Some(plan) = plan.as_object() else { wrong!("plan: expected {{ name, steps }}") };
    let name = words(plan.get("name"), "name", NAME)?;
    let (steps, after) =
        check_steps(plan.get("steps"), profiles, &[], "steps")?.into_iter().unzip::<_, _, Vec<_>, Vec<_>>();
    let limits = plan.get("limits");
    let is_shared = |step: &Step| step.compute.is_some();
    let known = limits.map(|limits| check_limits(limits, steps.iter().any(is_shared))).transpose()?;
    let known = known.unwrap_or(DEFAULTS);
    if steps.len() > known.max_steps {
        wrong!(
            "limits.maxSteps: the plan has {0} steps, over the limit of {1} executions per run; set \"limits\": \
             {{ \"maxSteps\": {0} }} or more, up to {2}",
            steps.len(),
            known.max_steps,
            MOST.max_steps
        );
    }
    let named = limits.and_then(Value::as_object).map(|limits| {
        let named = ["maxConcurrent", "maxSteps"].into_iter().filter_map(|key| Some((key, limits.get(key)?.clone())));
        json!(named.collect::<HashMap<_, _>>())
    });
    Ok((Plan { name, steps, limits: named }, after, known))
}

/// Machines of others hold as many steps at once as they like, so a plan that uses one may name any number.
fn check_limits(limits: &Value, is_shared: bool) -> Checked<Limits> {
    let Some(limits) = limits.as_object() else { wrong!("limits: expected {{ maxConcurrent, maxSteps }}") };
    let limit = |key: &str, default: usize, most: usize| match limits.get(key) {
        None => Ok(default),
        Some(limit) => match limit.as_u64() {
            Some(limit) if (1..=most as u64).contains(&limit) => Ok(limit as usize),
            _ => Err(format!("limits.{key}: expected an integer from 1 to {most}")),
        },
    };
    let most = if is_shared { i32::MAX as usize } else { MOST.max_concurrent };
    Ok(Limits {
        max_concurrent: limit("maxConcurrent", DEFAULTS.max_concurrent, most)?,
        max_steps: limit("maxSteps", DEFAULTS.max_steps, MOST.max_steps)?,
    })
}

/// Steps that join `others`, each with all that it waits for.
pub fn check_steps(
    steps: Option<&Value>,
    profiles: &[String],
    others: &[Link],
    field: &str,
) -> Checked<Vec<(Step, Vec<String>)>> {
    let Some(steps) = steps.and_then(Value::as_array).filter(|steps| !steps.is_empty()) else {
        wrong!("{field}: expected at least one step")
    };
    if steps.len() + others.len() > STEPS {
        wrong!("{field}: a run holds at most {STEPS} steps");
    }
    let mut ids = others.iter().map(|link| link.id).collect::<HashSet<_>>();
    let mut read = vec![];
    for (i, step) in steps.iter().enumerate() {
        let at = format!("{field}[{i}]");
        let Some(step) = step.as_object() else { wrong!("{at}: expected an object with id and task") };
        let id = step.get("id").and_then(Value::as_str).filter(|id| is_id(id));
        let Some(id) = id else { wrong!("{at}.id: expected a letter then up to 31 letters, digits, _ or -") };
        if ["item", "index", "steps"].contains(&id) {
            wrong!("{at}.id: \"{id}\" is reserved");
        }
        if !ids.insert(id) {
            wrong!("{at}.id: \"{id}\" is used twice");
        }
        let has = |field: &str| step.get(field).is_some_and(|value| !value.is_null());
        if has("compute") && has("machine") {
            wrong!(
                "{at}.machine: a step runs on another machine of the group or on a shared-project host, not both; \
                 drop machine or compute"
            );
        }
        if let Some(unknown) = step.keys().find(|key| !FIELDS.contains(&&***key)) {
            wrong!("{at}.{unknown}: not a step field; expected one of {}", FIELDS.join(", "));
        }
        read.push((at, id, step));
    }
    let steps = read
        .into_iter()
        .map(|(at, id, step)| Reading { at: &at, id, ids: &ids, after: vec![] }.step(step, profiles))
        .collect::<Checked<Vec<_>>>()?;
    let graph = others.iter().copied().chain(steps.iter().map(|(step, after)| link(step, after))).collect::<Vec<_>>();
    let mut over = HashSet::new();
    for (step, _) in &steps {
        if let Some(cycle) = cycle(&graph, &step.id, &mut vec![], &mut over) {
            wrong!("{field}: cycle {cycle}");
        }
    }
    check_loops(&steps, others.len(), &graph, field)?;
    Ok(steps)
}

fn is_id(id: &str) -> bool {
    id.len() <= 32 && id.starts_with(|first: char| first.is_ascii_alphabetic()) && is_name(id)
}

#[cfg(test)]
mod tests {
    use super::{check, link};
    use crate::workflows::graph::levels;
    use serde_json::{Value, json};

    fn plan(steps: Value) -> Value {
        json!({ "name": "Test", "steps": steps })
    }

    #[test]
    fn a_step_waits_for_all_that_it_reads() {
        let steps = json!([
            { "id": "a", "task": "a" },
            { "id": "b", "task": "{{ a.files.0 }} {{item}}", "forEach": "a.files" },
            { "id": "c", "task": "c", "after": ["a"], "when": { "path": "b", "notEmpty": true } },
            { "id": "d", "task": "d" },
        ]);
        let (plan, after, limits) = check(&plan(steps), &[]).unwrap();
        assert_eq!(after, [vec![], vec!["a"], vec!["a", "b"], vec![]] as [Vec<&str>; 4]);
        assert_eq!((limits.max_concurrent, limits.max_steps), (3, 24));
        let graph = plan.steps.iter().zip(&after).map(|(step, after)| link(step, after)).collect::<Vec<_>>();
        assert_eq!(levels(&graph), [vec!["a", "d"], vec!["b"], vec!["c"]]);
    }

    #[test]
    fn a_plan_that_uses_machines_of_others_has_as_many_steps_at_once_as_it_likes() {
        let host = json!({ "ownerCoreId": "a".repeat(64), "coreId": "b".repeat(64), "projectId": "shed" });
        let compute = json!({ "sharedProjectId": "1", "profileId": "1", "host": host, "baseCommit": "c".repeat(40) });
        let steps = json!([{ "id": "a", "task": "a", "compute": compute }]);
        let plan = json!({ "name": "Test", "steps": steps, "limits": { "maxConcurrent": 20 } });
        assert_eq!(check(&plan, &[]).unwrap().2.max_concurrent, 20);
    }

    #[test]
    fn a_plan_says_what_is_wrong_with_it() {
        let step = |more: Value| {
            let mut step = json!({ "id": "a", "task": "a" });
            step.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!([step, { "id": "b", "task": "{{a}}" }])
        };
        let verdict = json!({ "path": "c", "equals": "yes" });
        let looped = |more: Value| {
            let mut middle = json!({ "id": "b", "task": "b", "after": ["a"] });
            middle.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!([
                { "id": "a", "task": "a" },
                middle,
                { "id": "c", "task": "c", "after": ["b"], "repeat": { "from": "a", "until": verdict } },
                { "id": "d", "task": "d", "after": ["c"] },
            ])
        };
        assert!(check(&plan(looped(json!({}))), &[]).is_ok());
        for (steps, wrong) in [
            (json!([]), "steps: expected at least one step"),
            (step(json!({ "id": "1a" })), "steps[0].id: expected a letter then up to 31 letters, digits, _ or -"),
            (step(json!({ "id": "item" })), "steps[0].id: \"item\" is reserved"),
            (step(json!({ "id": "b" })), "steps[1].id: \"b\" is used twice"),
            (step(json!({ "task": " " })), "steps[0].task: expected 1 to 12000 characters"),
            (step(json!({ "depends": [] })), "steps[0].depends: not a step field; expected one of id, task, title"),
            (step(json!({ "machine": " " })), "steps[0].machine: expected 1 to 128 characters"),
            (step(json!({ "machine": "m3", "compute": {} })), "steps[0].machine: a step runs on another machine of"),
            (looped(json!({ "machine": "m3" })), "steps[1].machine: b runs again in the loop of c"),
            (step(json!({ "profile": "big" })), "steps[0].profile: \"big\" is not a profile of this thread; none is"),
            (step(json!({ "task": "{{a}}" })), "steps[0].task: a step cannot read its own output"),
            (step(json!({ "task": "{{item}}" })), "steps[0].task: {{item}} exists only in a step with forEach"),
            (step(json!({ "after": ["x"] })), "steps[0].after[0]: no step \"x\""),
            (step(json!({ "after": ["b"] })), "steps: cycle a -> b -> a"),
            (step(json!({ "when": { "path": "b" } })), "steps[0].when: expected exactly one of equals, notEquals"),
            (step(json!({ "output": ["string", "any"] })), "steps[0].output: a list shape holds exactly one item"),
            (step(json!({ "output": { "n": "int" } })), "steps[0].output.n: expected \"string\", \"number\""),
            (step(json!({ "worktree": 1 })), "steps[0].worktree: expected true or false"),
            (step(json!({ "context": 3 })), "steps[0].context: expected a preset name or { preset, keep, drop"),
            (
                step(json!({ "context": { "drop": ["memory"] } })),
                "steps[0].context.drop: expected a list of instructions, guides, mcp, hooks",
            ),
            (looped(json!({ "worktree": true })), "steps[1].worktree: b runs again in the loop of c"),
            (looped(json!({ "checkpoint": true })), "steps[1].checkpoint: b runs again in the loop of c"),
            (looped(json!({ "milestone": true })), "steps[1].milestone: b runs again in the loop of c"),
            (step(json!({ "milestone": true, "checkpoint": true })), "steps[0].milestone: a checkpoint tells its"),
            (looped(json!({ "repeat": { "from": "a", "until": verdict } })), "steps: cycle b -> c -> b"),
            (
                json!([{ "id": "a", "task": "a" }, { "id": "c", "task": "c", "repeat": { "from": "a", "until": verdict } }]),
                "steps[1].repeat.from: \"a\" is not a step c depends on",
            ),
            (
                json!([
                    { "id": "a", "task": "a" },
                    { "id": "c", "task": "c {{a}}", "repeat": { "from": "a", "until": verdict } },
                    { "id": "d", "task": "{{a}}" },
                ]),
                "steps[2]: d reads a, which the loop of c runs again; make it wait for c",
            ),
        ] {
            let said = check(&plan(steps.clone()), &[]).expect_err(&steps.to_string());
            assert!(said.starts_with(wrong), "{said}\n{wrong}");
        }
        let limited = |limits: Value| json!({ "name": "x", "limits": limits, "steps": step(json!({})) });
        for (limits, wrong) in [
            (json!({ "maxConcurrent": 0 }), "limits.maxConcurrent: expected an integer from 1 to "),
            (json!({ "maxSteps": 1 }), "limits.maxSteps: the plan has 2 steps, over the limit of 1 executions per run"),
        ] {
            let said = check(&limited(limits), &[]).unwrap_err();
            assert!(said.starts_with(wrong), "{said}");
        }
    }
}
