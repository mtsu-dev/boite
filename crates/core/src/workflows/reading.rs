//! One step of a plan, read field by field.

use super::{
    plan::{Checked, NAME, wrong},
    values::{holes, is_name},
};
use crate::context;
use api::{
    team::CONVERSATION,
    workflows::{Borrowed, Condition, Repeat, Shape, Step},
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub type Fields = Map<String, Value>;

/// The longest task, in characters.
pub const TASK: usize = 12_000;
const ROUNDS: u64 = 10;
const DEFAULT_ROUNDS: u32 = 3;

/// How deep a shape goes.
const DEPTH: usize = 5;
const KEYS: usize = 32;

const OPS: [&str; 5] = ["equals", "notEquals", "in", "notEmpty", "empty"];

pub fn words(value: Option<&Value>, field: &str, most: usize) -> Checked<String> {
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
pub struct Reading<'a> {
    pub at: &'a str,
    pub id: &'a str,
    pub ids: &'a HashSet<&'a str>,
    /// What it waits for, as far as it was read.
    pub after: Vec<String>,
}

impl Reading<'_> {
    pub fn step(mut self, step: &Fields, profiles: &[String]) -> Checked<(Step, Vec<String>)> {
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
        let trimmed = |text: String| text.trim().to_string();
        let (machine, project) = (text("machine", 128)?.map(trimmed), text("project", 4096)?.map(trimmed));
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
        let (worktree, checkpoint, milestone) = (flag("worktree")?, flag("checkpoint")?, flag("milestone")?);
        if checkpoint && milestone {
            wrong!("{at}.milestone: a checkpoint tells its result too, and holds what comes after; keep one of them");
        }
        let context = optional("context").map(api::from_value).transpose();
        let Ok(context) = context else {
            wrong!("{at}.context: expected a preset name or {{ preset, keep, drop, tools, rules }}")
        };
        let compute = step.get("compute").map(|compute| borrowed(compute, at)).transpose()?;
        if compute.is_some()
            && (worktree || ["model", "profile", "effort", "context"].iter().any(|it| optional(it).is_some()))
        {
            wrong!("{at}.compute: the host owns model, effort, permissions, context and checkout");
        }
        if compute.is_some() && optional("project").is_some() {
            wrong!("{at}.project: the shared-project host owns the checkout");
        }
        if let Some(Err(error)) = context.clone().map(context::read) {
            wrong!("{at}.{}", error.problem().message);
        }
        let profile = profile.filter(|name| name != CONVERSATION || profiles.contains(name));
        let id = self.id.to_string();
        let step = Step {
            id,
            title,
            profile,
            model,
            effort,
            context,
            machine,
            project,
            task,
            after,
            for_each,
            when,
            output,
            repeat,
            checkpoint,
            milestone,
            worktree,
            compute,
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

/// The machine of somebody else that a step is for.
fn borrowed(value: &Value, at: &str) -> Checked<Borrowed> {
    let is_hex = |word: &str, long: &[usize]| {
        long.contains(&word.len()) && word.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    };
    let is_sound = |it: &Borrowed| {
        let ids = [&it.host.owner_core_id, &it.host.core_id];
        ids.iter().all(|id| is_hex(id, &[64])) && is_hex(&it.base_commit, &[40, 64])
    };
    let Some(found) = api::from_value::<Borrowed>(value).ok().filter(is_sound) else {
        wrong!("{at}.compute: expected a shared-project endpoint and full base commit")
    };
    let names = [("sharedProjectId", 100), ("profileId", 128), ("host.projectId", 128)];
    for (name, most) in names {
        let given = name.split('.').try_fold(value, |value, part| value.get(part));
        words(given, &format!("{at}.compute.{name}"), most)?;
    }
    Ok(found)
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
        _ => api::from_value(&json!({ "path": path, op: value })).map_err(|error| format!("{field}: {error}")),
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
        _ => api::from_value(value).map(Shape::One).map_err(|_| {
            format!("{field}: expected \"string\", \"number\", \"boolean\", \"any\", [shape] or {{ key: shape }}")
        }),
    }
}
