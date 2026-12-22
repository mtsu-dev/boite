//! A plan, checked whole before anything of it starts: a refusal names the field and what it should have been.

use super::values::{holes, is_name};
use api::{
    team::CONVERSATION,
    workflows::{Condition, Limits, Plan, Repeat, Run, Shape, Step},
};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// What was wrong, for whoever wrote the plan.
pub type Checked<T> = Result<T, String>;
type Fields = Map<String, Value>;

/// How many steps a run can have.
const STEPS: usize = 32;
const DEFAULTS: Limits = Limits { max_concurrent: 3, max_steps: 24 };
const MOST: Limits = Limits { max_concurrent: 8, max_steps: 64 };
/// The longest task, in characters.
pub const TASK: usize = 12_000;
const ROUNDS: u64 = 10;
const DEFAULT_ROUNDS: u32 = 3;
const NAME: usize = 80;
/// How deep a shape goes.
const DEPTH: usize = 5;
const KEYS: usize = 32;

const FIELDS: [&str; 14] = [
    "id",
    "task",
    "title",
    "after",
    "forEach",
    "when",
    "output",
    "repeat",
    "checkpoint",
    "model",
    "effort",
    "profile",
    "context",
    "worktree",
];
const ELSEWHERE: [&str; 3] = ["machine", "project", "compute"];
const OPS: [&str; 5] = ["equals", "notEquals", "in", "notEmpty", "empty"];

macro_rules! wrong {
    ($($text:tt)+) => { return Err(format!($($text)+)) };
}

/// A step among the others: what it waits for, and where the loop that it closes begins.
#[derive(Clone, Copy)]
pub struct Link<'a> {
    pub id: &'a str,
    pub after: &'a [String],
    pub from: Option<&'a str>,
}

pub fn links(run: &Run) -> Vec<Link<'_>> {
    run.nodes.iter().zip(&run.plan.steps).map(|(node, step)| link(step, &node.after)).collect()
}

pub fn link<'a>(step: &'a Step, after: &'a [String]) -> Link<'a> {
    Link { id: &step.id, after, from: step.repeat.as_ref().map(|repeat| repeat.from.as_str()) }
}

/// A plan, what each of its steps waits for, and its limits.
pub fn check(plan: &Value, profiles: &[String]) -> Checked<(Plan, Vec<Vec<String>>, Limits)> {
    let Some(plan) = plan.as_object() else { wrong!("plan: expected {{ name, steps }}") };
    let name = words(plan.get("name"), "name", NAME)?;
    let (steps, after) =
        check_steps(plan.get("steps"), profiles, &[], "steps")?.into_iter().unzip::<_, _, Vec<_>, Vec<_>>();
    let limits = plan.get("limits");
    let known = limits.map(check_limits).transpose()?.unwrap_or(DEFAULTS);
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

fn check_limits(limits: &Value) -> Checked<Limits> {
    let Some(limits) = limits.as_object() else { wrong!("limits: expected {{ maxConcurrent, maxSteps }}") };
    let limit = |key: &str, default: usize, most: usize| match limits.get(key) {
        None => Ok(default),
        Some(limit) => match limit.as_u64() {
            Some(limit) if (1..=most as u64).contains(&limit) => Ok(limit as usize),
            _ => Err(format!("limits.{key}: expected an integer from 1 to {most}")),
        },
    };
    Ok(Limits {
        max_concurrent: limit("maxConcurrent", DEFAULTS.max_concurrent, MOST.max_concurrent)?,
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
        if let Some(away) = ELSEWHERE.iter().find(|field| step.get(**field).is_some_and(|value| !value.is_null())) {
            wrong!("{at}.{away}: this version of Boite knows no other machine and no other project here: leave it out");
        }
        if let Some(unknown) = step.keys().find(|key| !FIELDS.contains(&&***key) && !ELSEWHERE.contains(&&***key)) {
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

fn words(value: Option<&Value>, field: &str, most: usize) -> Checked<String> {
    match value.and_then(Value::as_str) {
        Some(text) if !text.trim().is_empty() && text.chars().count() <= most => Ok(text.into()),
        _ => Err(format!("{field}: expected 1 to {most} characters")),
    }
}

/// `step.field.0`, without the spaces around it.
fn path(path: Option<&Value>, field: &str) -> Checked<String> {
    let Some(path) = path.and_then(Value::as_str).map(str::trim).filter(|path| !path.is_empty()) else {
        wrong!("{field}: expected a path such as step.field")
    };
    if !path.split('.').all(is_name) {
        wrong!("{field}: \"{path}\" is not a path; use step.field.0 with letters, digits, _ or -");
    }
    Ok(path.into())
}

pub fn head(path: &str) -> &str {
    path.split('.').next().unwrap_or_default()
}

/// One step on its way from what was written to what it is.
struct Reading<'a> {
    at: &'a str,
    id: &'a str,
    ids: &'a HashSet<&'a str>,
    /// What it waits for, as far as it was read.
    after: Vec<String>,
}

impl Reading<'_> {
    fn step(mut self, step: &Fields, profiles: &[String]) -> Checked<(Step, Vec<String>)> {
        let at = self.at;
        // `null` is the same as nothing for what has no other way to say so.
        let optional = |field: &str| step.get(field).filter(|value| !value.is_null());
        let text = |field: &str, most| {
            optional(field).map(|value| words(Some(value), &format!("{at}.{field}"), most)).transpose()
        };
        let flag = |field: &str| match optional(field) {
            Some(value) => value.as_bool().ok_or_else(|| format!("{at}.{field}: expected true or false")),
            None => Ok(false),
        };
        let profile = text("profile", 64)?;
        if let Some(name) = profile.as_ref().filter(|name| *name != CONVERSATION && !profiles.contains(name)) {
            let known = match profiles {
                [] => "none is configured:".into(),
                _ => format!("expected one of {}, or", profiles.join(", ")),
            };
            wrong!(
                "{at}.profile: \"{name}\" is not a profile of this thread; {known} leave profile out to run the step \
                 on the conversation's model"
            );
        }
        let (model, effort) = (text("model", 256)?, text("effort", 32)?);
        let task = words(step.get("task"), &format!("{at}.task"), TASK)?;
        let title = step.get("title").map(|title| words(Some(title), &format!("{at}.title"), NAME)).transpose()?;
        let after = step.get("after").map(|after| self.after(after)).transpose()?;
        let for_each = step.get("forEach").map(|list| path(Some(list), &format!("{at}.forEach"))).transpose()?;
        if let Some(list) = &for_each {
            self.need(list, &format!("{at}.forEach"), false)?;
        }
        let when = step.get("when").map(|when| condition(when, &format!("{at}.when"))).transpose()?;
        if let Some(when) = &when {
            self.need(&when.path, &format!("{at}.when.path"), false)?;
        }
        for (_, hole) in holes(&task) {
            let read = path(Some(&json!(hole)), &format!("{at}.task {{{{{hole}}}}}"))?;
            self.need(&read, &format!("{at}.task"), for_each.is_some())?;
        }
        let output = step.get("output").map(|shape| self::shape(shape, &format!("{at}.output"), 0)).transpose()?;
        let repeat = step.get("repeat").map(|repeat| self.repeat(repeat)).transpose()?;
        let (worktree, checkpoint) = (flag("worktree")?, flag("checkpoint")?);
        let context = optional("context").map(|context| serde_json::from_value(context.clone())).transpose();
        let Ok(context) = context else {
            wrong!("{at}.context: expected a preset name or {{ preset, keep, drop, tools, rules }}")
        };
        let profile = profile.filter(|name| name != CONVERSATION || profiles.contains(name));
        let id = self.id.to_string();
        let step = Step {
            id,
            title,
            profile,
            model,
            effort,
            context,
            task,
            after,
            for_each,
            when,
            output,
            repeat,
            checkpoint,
            worktree,
        };
        Ok((step, self.after))
    }

    /// It reads what this path starts with, and so waits for it.
    fn need(&mut self, path: &str, field: &str, in_list: bool) -> Checked<()> {
        let head = head(path);
        if head == "item" || head == "index" {
            if !in_list {
                wrong!("{field}: {{{{{head}}}}} exists only in a step with forEach");
            }
            return Ok(());
        }
        if head == self.id {
            wrong!("{field}: a step cannot read its own output");
        }
        if !self.ids.contains(head) {
            wrong!("{field}: no step \"{head}\"");
        }
        if !self.after.iter().any(|known| known == head) {
            self.after.push(head.into());
        }
        Ok(())
    }

    fn after(&mut self, after: &Value) -> Checked<Vec<String>> {
        let Some(after) = after.as_array() else { wrong!("{}.after: expected a list of step ids", self.at) };
        let mut named = vec![];
        for (i, id) in after.iter().enumerate() {
            let id = id.as_str().map_or_else(|| id.to_string(), Into::into);
            self.need(&id, &format!("{}.after[{i}]", self.at), false)?;
            named.push(id);
        }
        Ok(named)
    }

    fn repeat(&mut self, repeat: &Value) -> Checked<Repeat> {
        let at = format!("{}.repeat", self.at);
        let Some(repeat) = repeat.as_object() else { wrong!("{at}: expected {{ from, until, max }}") };
        let Some(from) = repeat.get("from").and_then(Value::as_str).filter(|from| self.ids.contains(from)) else {
            wrong!("{at}.from: expected this step or a step it depends on")
        };
        let until = condition(repeat.get("until").unwrap_or(&Value::Null), &format!("{at}.until"))?;
        // The one place where a step reads what it answered itself.
        if head(&until.path) != self.id {
            self.need(&until.path, &format!("{at}.until.path"), false)?;
        }
        let max = match repeat.get("max").filter(|max| !max.is_null()) {
            None => DEFAULT_ROUNDS,
            Some(max) => match max.as_u64() {
                Some(max) if (2..=ROUNDS).contains(&max) => max as u32,
                _ => wrong!("{at}.max: expected an integer from 2 to {ROUNDS}, the first round included"),
            },
        };
        Ok(Repeat { from: from.into(), until, max })
    }
}

fn condition(value: &Value, field: &str) -> Checked<Condition> {
    let Some(asked) = value.as_object() else {
        wrong!("{field}: expected {{ path, equals | notEquals | in | notEmpty | empty }}")
    };
    let path = path(asked.get("path"), &format!("{field}.path"))?;
    let ops = OPS.into_iter().filter(|op| asked.contains_key(*op)).collect::<Vec<_>>();
    let [op] = ops[..] else { wrong!("{field}: expected exactly one of equals, notEquals, in, notEmpty or empty") };
    let scalar = |value: &Value| !value.is_array() && !value.is_object();
    let value = &asked[op];
    match op {
        "equals" | "notEquals" if !scalar(value) => {
            wrong!("{field}.{op}: expected a string, number, boolean or null")
        }
        "in" if !value.as_array().is_some_and(|all| (1..=32).contains(&all.len()) && all.iter().all(scalar)) => {
            wrong!("{field}.in: expected a list of 1 to 32 strings, numbers, booleans or null")
        }
        "notEmpty" | "empty" if *value != json!(true) => wrong!("{field}.{op}: expected true"),
        _ => serde_json::from_value(json!({ "path": path, op: value })).map_err(|error| format!("{field}: {error}")),
    }
}

fn shape(value: &Value, field: &str, depth: usize) -> Checked<Shape> {
    if depth > DEPTH {
        wrong!("{field}: shapes nest at most {DEPTH} levels");
    }
    match value {
        Value::Array(items) => match &items[..] {
            [item] => Ok(Shape::List(Box::new([shape(item, &format!("{field}[0]"), depth + 1)?]))),
            _ => Err(format!("{field}: a list shape holds exactly one item shape, such as [\"string\"]")),
        },
        Value::Object(keys) => {
            if !(1..=KEYS).contains(&keys.len()) {
                wrong!("{field}: an object shape has 1 to {KEYS} keys");
            }
            if let Some(key) = keys.keys().find(|key| !is_name(key)) {
                wrong!("{field}.{key}: keys use letters, digits, _ or -");
            }
            let inner =
                |(key, inner): (&String, _)| Ok((key.clone(), shape(inner, &format!("{field}.{key}"), depth + 1)?));
            keys.iter().map(inner).collect::<Checked<_>>().map(Shape::Object)
        }
        _ => serde_json::from_value(value.clone()).map(Shape::One).map_err(|_| {
            format!("{field}: expected \"string\", \"number\", \"boolean\", \"any\", [shape] or {{ key: shape }}")
        }),
    }
}

fn after<'a>(graph: &[Link<'a>], id: &str) -> &'a [String] {
    graph.iter().find(|link| link.id == id).map_or(&[], |link| link.after)
}

/// The way from a step back to itself.
fn cycle<'a>(graph: &[Link<'a>], id: &'a str, trail: &mut Vec<&'a str>, over: &mut HashSet<&'a str>) -> Option<String> {
    if over.contains(id) {
        return None;
    }
    if let Some(start) = trail.iter().position(|step| *step == id) {
        return Some([&trail[start..], &[id]].concat().join(" -> "));
    }
    trail.push(id);
    let found = after(graph, id).iter().find_map(|before| cycle(graph, before, trail, over));
    trail.pop();
    over.insert(id);
    found
}

/// Every step that one waits for, directly or not.
fn upstream<'a>(graph: &[Link<'a>], id: &str) -> HashSet<&'a str> {
    let (mut found, mut next) = (HashSet::new(), after(graph, id).iter().collect::<Vec<_>>());
    while let Some(id) = next.pop() {
        if found.insert(id.as_str()) {
            next.extend(after(graph, id));
        }
    }
    found
}

/// The steps that a loop runs again: its first, its last and those between them.
pub fn body(graph: &[Link], from: &str, to: &str) -> HashSet<String> {
    let between = upstream(graph, to).into_iter().filter(|id| upstream(graph, id).contains(from));
    between.chain([from, to]).map(String::from).collect()
}

/// A loop goes back to a step that its last one waits for, looks at something that changes, and holds no other. The
/// steps outside read it through its last one, which ends once. One that runs again does so in the same conversation.
fn check_loops(steps: &[(Step, Vec<String>)], others: usize, graph: &[Link], field: &str) -> Checked<()> {
    let at = |id: &str| match steps.iter().position(|(step, _)| step.id == id) {
        Some(at) => format!("{field}[{at}]"),
        None => field.into(),
    };
    for (step, _) in steps {
        let Some(Repeat { from, until, .. }) = &step.repeat else { continue };
        let (to, here) = (&step.id, at(&step.id));
        if from != to && !upstream(graph, to).contains(from.as_str()) {
            wrong!(
                "{here}.repeat.from: \"{from}\" is not a step {to} depends on; a loop goes back to this step or one \
                 before it"
            );
        }
        if graph[..others].iter().any(|link| link.id == from) {
            wrong!(
                "{here}.repeat.from: \"{from}\" is already in the run; extend adds a loop with every step it runs again"
            );
        }
        let body = body(graph, from, to);
        let read = head(&until.path);
        if !body.contains(read) {
            wrong!(
                "{here}.repeat.until.path: {read} is outside the loop from {from}, so it would read the same each round"
            );
        }
        for (inner, _) in steps.iter().filter(|(inner, _)| body.contains(&inner.id)) {
            let (id, here) = (&inner.id, at(&inner.id));
            if id != to && inner.repeat.is_some() {
                wrong!("{here}.repeat: {id} runs again in the loop of {to}; loops do not nest");
            }
            if id != to && inner.checkpoint {
                wrong!(
                    "{here}.checkpoint: {id} runs again in the loop of {to}; put the checkpoint on {to}, which holds \
                     once the loop is over"
                );
            }
            if inner.worktree {
                wrong!(
                    "{here}.worktree: {id} runs again in the loop of {to} and reuses its conversation in this \
                     checkout; drop worktree"
                );
            }
        }
    }
    let loops = graph.iter().filter_map(|link| Some((link.id, body(graph, link.from?, link.id)))).collect::<Vec<_>>();
    for (i, (to, body)) in loops.iter().enumerate() {
        if let Some((other, _)) = loops[i + 1..].iter().find(|(_, other)| !body.is_disjoint(other)) {
            wrong!("{field}: the loops of {to} and {other} share steps; loops do not nest or overlap");
        }
        for link in graph.iter().filter(|link| !body.contains(link.id)) {
            if let Some(inner) = link.after.iter().find(|before| before != to && body.contains(*before)) {
                let id = link.id;
                wrong!("{}: {id} reads {inner}, which the loop of {to} runs again; make it wait for {to}", at(id));
            }
        }
    }
    Ok(())
}

/// The steps by how many others they wait for in a row.
pub fn levels(graph: &[Link]) -> Vec<Vec<String>> {
    let mut depths = HashMap::<&str, usize>::new();
    while depths.len() < graph.len() {
        for link in graph {
            let before = link.after.iter().map(|id| depths.get(id.as_str()).copied()).collect::<Option<Vec<_>>>();
            if let Some(before) = before {
                depths.insert(link.id, before.into_iter().max().map_or(0, |deepest| deepest + 1));
            }
        }
    }
    let mut levels = vec![vec![]; depths.values().max().map_or(0, |deepest| deepest + 1)];
    graph.iter().for_each(|link| levels[depths[link.id]].push(link.id.to_string()));
    levels
}

#[cfg(test)]
mod tests {
    use super::{check, levels, link};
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
            (step(json!({ "machine": "m3" })), "steps[0].machine: this version of Boite knows no other machine"),
            (step(json!({ "profile": "big" })), "steps[0].profile: \"big\" is not a profile of this thread; none is"),
            (step(json!({ "task": "{{a}}" })), "steps[0].task: a step cannot read its own output"),
            (step(json!({ "task": "{{item}}" })), "steps[0].task: {{item}} exists only in a step with forEach"),
            (step(json!({ "after": ["x"] })), "steps[0].after[0]: no step \"x\""),
            (step(json!({ "after": ["b"] })), "steps: cycle a -> b -> a"),
            (step(json!({ "when": { "path": "b" } })), "steps[0].when: expected exactly one of equals, notEquals"),
            (step(json!({ "output": ["string", "any"] })), "steps[0].output: a list shape holds exactly one item"),
            (step(json!({ "output": { "n": "int" } })), "steps[0].output.n: expected \"string\", \"number\""),
            (step(json!({ "worktree": 1 })), "steps[0].worktree: expected true or false"),
            (looped(json!({ "worktree": true })), "steps[1].worktree: b runs again in the loop of c"),
            (looped(json!({ "checkpoint": true })), "steps[1].checkpoint: b runs again in the loop of c"),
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
