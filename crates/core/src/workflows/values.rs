//! What steps answered, as others read it: by a path, in a task, in a condition. And whether an answer has the shape it
//! was to have.

use crate::words::{short, start};
use api::workflows::{Condition, Kind, Shape, Test};
use serde_json::{Value, json};
use std::ops::Range;

/// The longest answer in a shape, in characters of JSON.
const LONGEST: usize = 16_000;
const LABEL: usize = 60;

/// An answer, or as much of it as there is room for.
pub fn clip(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.into();
    }
    start(text, most.saturating_sub(40)) + "\n[Truncated; the step's conversation has the rest.]"
}

pub fn is_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// What a path leads to in these values. A name read in a list is read in each of its items, and what they have is one
/// list; `every` keeps the items without it, as `null`.
fn read(value: &Value, path: &[&str], every: bool) -> Value {
    let Some((name, rest)) = path.split_first() else { return value.clone() };
    let next = |value: Option<&Value>| value.map_or(Value::Null, |value| read(value, rest, every));
    match value {
        Value::Object(fields) => next(fields.get(*name)),
        Value::Array(items) => match name.parse::<usize>() {
            Ok(at) => next(items.get(at)),
            Err(_) => next(Some(&items.iter().flat_map(|item| within(item, name, every)).collect())),
        },
        _ => Value::Null,
    }
}

fn within(item: &Value, name: &str, every: bool) -> Vec<Value> {
    match item.get(name) {
        Some(Value::Array(inner)) => inner.clone(),
        Some(inner) => vec![inner.clone()],
        None if every => vec![Value::Null],
        None => vec![],
    }
}

pub fn at(values: &Value, path: &str) -> Value {
    read(values, &path.split('.').collect::<Vec<_>>(), false)
}

/// Where a task has a `{{path}}`, and the path.
pub fn holes(task: &str) -> Vec<(Range<usize>, &str)> {
    let (mut found, mut from) = (vec![], 0);
    while let Some(start) = task[from..].find("{{").map(|at| from + at) {
        let inner = &task[start + 2..];
        let end = inner.find(['{', '}']).unwrap_or(inner.len());
        if inner[end..].starts_with("}}") {
            from = start + 2 + end + 2;
            found.push((start..from, inner[..end].trim()));
        } else {
            from = start + 1;
        }
    }
    found
}

/// The task with its holes filled. What is not there leaves nothing.
pub fn fill(task: &str, values: &Value) -> String {
    let (mut filled, mut from) = (String::new(), 0);
    for (hole, path) in holes(task) {
        filled += &task[from..hole.start];
        match at(values, path) {
            Value::Null => {}
            Value::String(text) => filled += &text,
            value => filled += &format!("{value:#}"),
        }
        from = hole.end;
    }
    filled + &task[from..]
}

pub fn holds(Condition { path, test }: &Condition, values: &Value) -> bool {
    let is_empty = || match at(values, path) {
        Value::Null | Value::Bool(false) => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        Value::Bool(true) | Value::Number(_) => false,
    };
    // Of a step that ran once per item, all of them have to match: one that says nothing does not.
    let all = |matches: &dyn Fn(&Value) -> bool| match read(values, &path.split('.').collect::<Vec<_>>(), true) {
        Value::Array(items) => !items.is_empty() && items.iter().all(matches),
        value => matches(&value),
    };
    match test {
        Test::NotEmpty(_) => !is_empty(),
        Test::Empty(_) => is_empty(),
        Test::Equals(wanted) => all(&|value| is_same(value, wanted)),
        Test::NotEquals(wanted) => !all(&|value| is_same(value, wanted)),
        Test::In(wanted) => all(&|value| wanted.iter().any(|wanted| is_same(value, wanted))),
    }
}

/// `1` and `1.0` are one number.
fn is_same(one: &Value, other: &Value) -> bool {
    one == other || one.is_number() && one.as_f64() == other.as_f64()
}

/// `review.verdict = "APPROVE"`
pub fn in_words(Condition { path, test }: &Condition) -> String {
    match test {
        Test::NotEmpty(_) => format!("{path} is not empty"),
        Test::Empty(_) => format!("{path} is empty"),
        Test::In(wanted) => format!("{path} in {}", json!(wanted)),
        Test::Equals(wanted) => format!("{path} = {wanted}"),
        Test::NotEquals(wanted) => format!("{path} != {wanted}"),
    }
}

/// The first place where a value has not its shape.
pub fn mismatch(value: &Value, shape: &Shape, path: &str) -> Option<String> {
    let expected = |what: &str| Some(format!("{path}: expected {what}"));
    match shape {
        Shape::One(Kind::Any) => None,
        Shape::One(Kind::String) if value.is_string() => None,
        Shape::One(Kind::Number) if value.is_number() => None,
        Shape::One(Kind::Boolean) if value.is_boolean() => None,
        Shape::One(Kind::String) => expected("a string"),
        Shape::One(Kind::Number) => expected("a number"),
        Shape::One(Kind::Boolean) => expected("true or false"),
        Shape::List(inner) => match value {
            Value::Array(items) => {
                items.iter().enumerate().find_map(|(i, item)| mismatch(item, &inner[0], &format!("{path}[{i}]")))
            }
            _ => expected("a list"),
        },
        Shape::Object(keys) => match value {
            Value::Object(fields) => keys.iter().find_map(|(key, inner)| match fields.get(key) {
                Some(value) => mismatch(value, inner, &format!("{path}.{key}")),
                None => Some(format!("{path}.{key}: missing")),
            }),
            _ => {
                let keys = keys.keys().map(String::as_str).collect::<Vec<_>>();
                expected(&format!("an object with {}", keys.join(", ")))
            }
        },
    }
}

/// Why a value cannot be what a step answers with.
pub fn unfit(value: &Value, shape: Option<&Shape>) -> Option<String> {
    let long = || {
        let size = value.to_string().chars().count();
        (size > LONGEST).then(|| format!("the output is {size} characters as JSON; the limit is {LONGEST}"))
    };
    shape.and_then(|shape| mismatch(value, shape, "output")).or_else(long)
}

/// The value that an answer gives, or what is wrong with it.
pub fn shaped(answer: &str, shape: &Shape) -> Result<Value, String> {
    let value = json_in(answer).ok_or("the answer has no ```json block")?;
    unfit(&value, Some(shape)).map_or(Ok(value), Err)
}

/// The last fenced block of an answer that is JSON, else all of it when that is.
fn json_in(answer: &str) -> Option<Value> {
    let blocks = blocks(answer);
    blocks.into_iter().rev().chain([answer]).find_map(|text| serde_json::from_str(text).ok())
}

fn blocks(answer: &str) -> Vec<&str> {
    let (mut found, mut rest) = (vec![], answer);
    while let Some(fence) = rest.find("```") {
        let opened = &rest[fence + 3..];
        let Some(end) = opened.find('\n') else { break };
        let named = opened[..end].strip_prefix("json").unwrap_or(&opened[..end]);
        if !named.trim().is_empty() {
            rest = &rest[fence + 1..];
            continue;
        }
        let body = &opened[end + 1..];
        let mut from = 0;
        let closing = body.split_inclusive('\n').find_map(|line| {
            let (start, bare) = (from, line.trim());
            from += line.len();
            (bare.len() >= 3 && bare.bytes().all(|byte| byte == b'`')).then_some(start)
        });
        let Some(closing) = closing else { break };
        found.push(&body[..closing]);
        rest = &body[from..];
    }
    found
}

/// What to know an item of a list by, on one line.
pub fn label(item: &Value) -> String {
    let named = ["title", "name", "path", "file", "id"].into_iter().find_map(|key| item.get(key));
    let text = match named.filter(|name| !name.is_null()).unwrap_or(item) {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    };
    short(&text, LABEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_goes_through_lists() {
        let values = json!({ "scan": { "files": ["a", "b"] }, "review": [{ "bugs": [1, 2] }, {}, { "bugs": 3 }] });
        for (path, every, expected) in [
            ("scan.files.1", false, json!("b")),
            ("scan.files.7", false, json!(null)),
            ("scan.none.deeper", false, json!(null)),
            ("review.bugs", false, json!([1, 2, 3])),
            ("review.bugs", true, json!([1, 2, null, 3])),
        ] {
            assert_eq!(read(&values, &path.split('.').collect::<Vec<_>>(), every), expected, "{path}");
        }
    }

    #[test]
    fn a_task_is_filled() {
        let values = json!({ "item": "x", "scan": { "n": 2, "all": ["a"] }, "skipped": null });
        for (task, expected) in [
            ("do {{item}} and {{ scan.n }}.", "do x and 2."),
            ("{{{item}}} {{skipped}}{{scan.none}}|", "{x} |"),
            ("{{scan.all}}", "[\n  \"a\"\n]"),
            ("{{ not closed } }}", "{{ not closed } }}"),
        ] {
            assert_eq!(fill(task, &values), expected, "{task}");
        }
    }

    #[test]
    fn a_condition_reads_all_the_items() {
        let values = json!({
            "one": { "ok": true, "n": 1, "none": [] }, "all": [{ "v": "yes" }, { "v": "yes" }],
            "some": [{ "v": "yes" }, {}], "skipped": null,
        });
        for (path, test, expected) in [
            ("one.ok", json!({ "equals": true }), true),
            ("one.n", json!({ "equals": 1.0 }), true),
            ("one.n", json!({ "in": [1, null] }), true),
            ("one.none", json!({ "empty": true }), true),
            ("one.none", json!({ "equals": null }), false),
            ("skipped.v", json!({ "equals": null }), true),
            ("skipped.v", json!({ "notEmpty": true }), false),
            ("all.v", json!({ "equals": "yes" }), true),
            ("some.v", json!({ "equals": "yes" }), false),
            ("some.v", json!({ "notEquals": "yes" }), true),
        ] {
            let mut condition = test.clone();
            condition["path"] = json!(path);
            let condition = serde_json::from_value(condition).unwrap();
            assert_eq!(holds(&condition, &values), expected, "{path} {test}");
        }
    }

    #[test]
    fn an_answer_gives_its_last_good_block() {
        let shape = serde_json::from_value(json!({ "n": "number", "of": ["string"] })).unwrap();
        for (answer, expected) in [
            ("```json\n{\"n\":1,\"of\":[]}\n```", Ok(json!({ "n": 1, "of": [] }))),
            ("{\"n\":1,\"of\":[\"a\"],\"more\":0}", Ok(json!({ "n": 1, "of": ["a"], "more": 0 }))),
            ("first ```\n{\"n\":1,\"of\":[]}\n```\nthen ```json \n{\"n\":2,\"of\":[]}\n  ````\nend", {
                Ok(json!({ "n": 2, "of": [] }))
            }),
            ("```json\n{\"n\":3,\"of\":[]}\n```\n```rust\nfn\n```\n", Ok(json!({ "n": 3, "of": [] }))),
            ("nothing", Err("the answer has no ```json block")),
            ("```json\n{\"n\":1,\"of\":[2]}\n```", Err("output.of[0]: expected a string")),
            ("{\"n\":1}", Err("output.of: missing")),
            ("[]", Err("output: expected an object with n, of")),
        ] {
            assert_eq!(shaped(answer, &shape), expected.map_err(String::from), "{answer}");
        }
    }

    #[test]
    fn an_item_is_known_by_its_name() {
        let long = "x".repeat(70);
        for (item, expected) in [
            (json!("two\n words"), "two words".into()),
            (json!({ "id": 3, "file": "a.rs" }), "a.rs".into()),
            (json!({ "x": 1 }), "{\"x\":1}".into()),
            (json!(long), "x".repeat(57) + "..."),
        ] {
            assert_eq!(label(&item), expected, "{item}");
        }
    }
}
