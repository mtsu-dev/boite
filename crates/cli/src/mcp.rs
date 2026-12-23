//! `boite mcp`: a few of these commands as the tools of an MCP server, for an agent whose program speaks that better
//! than it types. What it may ask is a [fixed list](TOOLS), always about its own conversation.

use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{agent::env as names, code, core::Principal};
use boite_core::update;
use client::Client;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{collections::HashMap, env};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, stdin, stdout},
    sync::mpsc::unbounded_channel,
    task::AbortHandle,
};

const TOOLS: &str = include_str!("mcp/tools.json");
/// The versions of the protocol with a handshake, the newest first.
const VERSIONS: [&str; 5] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05", "2024-10-07"];
/// The longest line it reads.
const LINE: usize = 64 << 10;
/// The largest answer of a tool, and what is shown of a larger one.
const LARGEST: usize = 256 << 10;
const PREVIEW: usize = 4000;
/// The tool that can take an hour.
const WAIT: &str = "boite_delegate_wait";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tool {
    name: String,
    /// The method of the core behind it.
    method: String,
    read_only: bool,
    description: String,
    /// The JSON Schema of what it takes.
    input: Value,
}

pub async fn run(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let client = enter().await?;
    let tools: &'static [Tool] = serde_json::from_str::<Vec<Tool>>(TOOLS)?.leak();
    let (says, mut said) = unbounded_channel::<Value>();
    let writes = tokio::spawn(async move {
        let mut output = stdout();
        while let Some(message) = said.recv().await {
            let line = format!("{message}\n");
            if output.write_all(line.as_bytes()).await.is_err() || output.flush().await.is_err() {
                return;
            }
        }
    });
    let mut calls = HashMap::<String, AbortHandle>::new();
    let mut input = BufReader::new(stdin());
    let mut line = vec![];
    loop {
        line.clear();
        if (&mut input).take(LINE as u64).read_until(b'\n', &mut line).await? == 0 {
            break;
        }
        if line.len() == LINE {
            bail!("a message is longer than {} KiB", LINE >> 10);
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_slice::<Value>(&line) else {
            says.send(failure(&Value::Null, code::PARSE, "Parse error"))?;
            continue;
        };
        let (id, params) = (message["id"].clone(), &message["params"]);
        calls.retain(|_, call| !call.is_finished());
        match message["method"].as_str() {
            Some("notifications/cancelled") => {
                // Nobody waits any more. What was asked of the core goes on.
                if let Some(call) = calls.remove(&params["requestId"].to_string()) {
                    call.abort();
                }
            }
            Some("tools/call") if !id.is_null() => {
                let (name, given) = (params["name"].as_str().unwrap_or_default(), params["arguments"].clone());
                let Some(tool) = tools.iter().find(|tool| tool.name == name) else {
                    says.send(failure(&id, code::INVALID_PARAMS, &format!("Tool {name} not found")))?;
                    continue;
                };
                let (client, says, number) = (client.clone(), says.clone(), id.to_string());
                let call = tokio::spawn(async move {
                    let result = match call(&client, tool, given).await {
                        Ok(value) => bounded(&value, false),
                        Err(error) => bounded(&json!({ "error": format!("{error:#}") }), true),
                    };
                    let _ = says.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                });
                calls.insert(number, call.abort_handle());
            }
            Some(method) if !id.is_null() => says.send(match answer(tools, method, params) {
                Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                None => failure(&id, code::UNKNOWN_METHOD, "Method not found"),
            })?,
            _ => {}
        }
    }
    calls.values().for_each(AbortHandle::abort);
    drop(says);
    writes.await?;
    Said::new([], &Value::Null)
}

/// A connection as the agent of a conversation, and as nobody else: an owner may do more than its tools say.
async fn enter() -> Result<Client> {
    const WHO: &str = "boite mcp requires an authenticated thread-bound agent identity";
    let given = |name| env::var(name).ok().filter(|value| !value.is_empty()).context(WHO);
    let (url, token, thread) = (given(names::URL)?, given(names::TOKEN)?, given(names::THREAD)?);
    let (client, welcome, _) = Client::connect(&url, &token, "mcp").await?;
    if welcome.principal != Principal::Agent || welcome.thread_id.is_none_or(|own| own.as_str() != thread) {
        bail!(WHO);
    }
    Ok(client)
}

fn answer(tools: &[Tool], method: &str, params: &Value) -> Option<Value> {
    let show = |tool: &Tool| {
        let mut hints = json!({ "readOnlyHint": tool.read_only, "openWorldHint": false });
        if !tool.read_only {
            hints["destructiveHint"] = true.into();
        }
        json!({ "name": tool.name, "description": tool.description, "inputSchema": tool.input, "annotations": hints })
    };
    Some(match method {
        "initialize" => {
            let version = VERSIONS.into_iter().find(|version| params["protocolVersion"] == *version);
            json!({
                "protocolVersion": version.unwrap_or(VERSIONS[0]),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "boite", "version": *update::VERSION },
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools.iter().map(show).collect::<Vec<_>>() }),
        _ => return None,
    })
}

async fn call(client: &Client, tool: &Tool, given: Value) -> Result<Value> {
    let given = if given.is_null() { json!({}) } else { given };
    check(&given, &tool.input, "arguments")?;
    let Value::Object(mut params) = given else { bail!("arguments must be an object") };
    let page = tool.input["properties"].get("offset").filter(|offset| !offset["default"].is_null());
    let page = page.map(|_| {
        let mut taken = |name: &str| {
            let given = params.remove(name).and_then(|value| value.as_u64());
            given.or(tool.input["properties"][name]["default"].as_u64()).unwrap_or_default() as usize
        };
        (taken("offset"), taken("limit"))
    });
    params.insert("threadId".into(), env::var(names::THREAD)?.into());
    // One that waits has a connection of its own: it ends with it, and the core does not wait for nobody.
    let own = if tool.name == WAIT { Some(enter().await?) } else { None };
    let answered = own.as_ref().unwrap_or(client).ask(&tool.method, &params.into()).await;
    let answer = answered.map_err(|problem| anyhow::anyhow!(problem.message))?;
    Ok(page.map_or(answer.clone(), |(offset, limit)| turn(&answer, offset, limit)))
}

/// One page of a list that the core gives whole.
fn turn(answer: &Value, offset: usize, limit: usize) -> Value {
    let all = [answer, &answer["agents"], &answer["matches"]].into_iter().find_map(Value::as_array);
    let (items, total) = (all.into_iter().flatten().skip(offset).take(limit), all.map_or(0, Vec::len));
    let next = Some(offset + limit).filter(|next| *next < total);
    json!({
        "items": items.collect::<Vec<_>>(),
        "unavailable": answer.get("unavailable").unwrap_or(&json!([])),
        "page": { "offset": offset, "limit": limit, "total": total, "nextOffset": next },
    })
}

/// The answer of a tool, as text and as what it is. One that is too large says so, and shows how it begins.
fn bounded(value: &Value, is_error: bool) -> Value {
    let show = |told: Value| {
        let mut result =
            json!({ "content": [{ "type": "text", "text": told.to_string() }], "structuredContent": told });
        if is_error {
            result["isError"] = true.into();
        }
        result
    };
    let whole = show(json!({ "result": value, "truncated": false }));
    let bytes = whole.to_string().len();
    if bytes <= LARGEST {
        return whole;
    }
    show(json!({
        "truncated": true,
        "bytes": bytes,
        "maxBytes": LARGEST,
        "preview": value.to_string().chars().take(PREVIEW).collect::<String>(),
        "next": "Use a smaller limit and offset/before when supported. This preview is not a complete result; do not \
            repeat mutations to recover output.",
    }))
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Refuses a value that a schema does not allow, by the words of JSON Schema that the tools use.
fn check(value: &Value, rule: &Value, place: &str) -> Result<()> {
    if let Some(words) = rule["enum"].as_array().filter(|words| !words.contains(value)) {
        bail!("{place} must be one of {}", json!(words));
    }
    let number = value.as_f64();
    let is_it = match rule["type"].as_str() {
        Some("object") => value.is_object(),
        Some("array") => value.is_array(),
        Some("string") => value.is_string(),
        Some("boolean") => value.is_boolean(),
        Some("number") => number.is_some(),
        Some("integer") => number.is_some_and(|number| number.fract() == 0.0),
        _ => true,
    };
    if !is_it {
        bail!("{place} must be of type {}", rule["type"].as_str().unwrap_or_default());
    }
    let limit = |name: &str| rule[name].as_f64();
    let within = |size: f64, least: &str, most: &str| {
        limit(least).is_none_or(|least| size >= least) && limit(most).is_none_or(|most| size <= most)
    };
    let fits = match value {
        Value::Number(_) => within(number.unwrap_or_default(), "minimum", "maximum"),
        Value::Array(items) => within(items.len() as f64, "minItems", "maxItems"),
        Value::String(text) => {
            // The one pattern there is: a name that a caller makes for what it asks.
            let is_named = |text: &str| text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte));
            within(text.encode_utf16().count() as f64, "minLength", "maxLength")
                && (rule["pattern"].is_null() || is_named(text))
        }
        _ => true,
    };
    if !fits {
        bail!("{place} must fit {rule}");
    }
    let known = &rule["properties"];
    for name in rule["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        value.get(name).with_context(|| format!("{place}.{name} is required"))?;
    }
    for (name, value) in value.as_object().filter(|_| known.is_object()).unwrap_or(&Map::new()) {
        let rule = known.get(name).with_context(|| format!("{place}.{name} is not known"))?;
        check(value, rule, &format!("{place}.{name}"))?;
    }
    for (place_in, item) in value.as_array().into_iter().flatten().enumerate() {
        check(item, &rule["items"], &format!("{place}[{place_in}]"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<Tool> {
        serde_json::from_str(TOOLS).unwrap()
    }

    #[test]
    fn the_list_is_small() {
        let tools = tools();
        let listed = answer(&tools, "tools/list", &Value::Null).unwrap();
        // Every conversation of an agent that has it pays for it.
        assert!((tools.len(), listed.to_string().len()) < (26, 14_000), "{}", listed.to_string().len());
        assert!(tools.iter().all(|tool| tool.input["additionalProperties"] == false));
        assert!(tools.iter().all(|tool| {
            [&Value::Null, &json!("^[A-Za-z0-9_-]+$")].contains(&&tool.input["properties"]["requestId"]["pattern"])
        }));
    }

    #[test]
    fn arguments_follow_their_schema() {
        let tools = tools();
        let cases = [
            ("boite_where", json!({}), ""),
            ("boite_where", json!({ "threadId": "other" }), "arguments.threadId is not known"),
            ("boite_contacts", json!({ "limit": 20 }), ""),
            ("boite_contacts", json!({ "limit": 101 }), "arguments.limit must fit"),
            ("boite_contacts", json!({ "limit": 1.5 }), "arguments.limit must be of type integer"),
            ("boite_delegate_send", json!({ "toThreadId": "a", "text": "b" }), "arguments.requestId is required"),
            ("boite_delegate_spawn", json!({ "task": "x", "requestId": "bad" }), "arguments.requestId must fit"),
            ("boite_delegate_spawn", json!({ "task": "x", "requestId": "a b c d e" }), "arguments.requestId must fit"),
            ("boite_delegate_spawn", json!({ "task": "x", "requestId": "once-1234" }), ""),
            (
                "boite_plan_set",
                json!({ "tasks": [{ "id": "1", "text": "a", "status": "later" }] }),
                "arguments.tasks[0].status must be one of",
            ),
            ("boite_settings_request", json!({ "reason": "a", "value": [1] }), ""),
        ];
        for (name, given, expected) in cases {
            let tool = tools.iter().find(|tool| tool.name == name).unwrap();
            let said =
                check(&given, &tool.input, "arguments").map_or_else(|error| error.to_string(), |()| String::new());
            assert!(said.starts_with(expected) && said.is_empty() == expected.is_empty(), "{name} {given}: {said}");
        }
    }

    #[test]
    fn a_large_answer_says_so_and_a_list_has_pages() {
        let large = bounded(&json!("é".repeat(LARGEST)), false);
        assert!(large.to_string().len() < LARGEST && large["structuredContent"]["truncated"] == true);
        let listed = json!({ "agents": [1, 2, 3], "unavailable": ["a"] });
        let page = turn(&listed, 1, 1);
        assert_eq!(
            (&page["items"], &page["unavailable"], &page["page"]["nextOffset"]),
            (&json!([2]), &json!(["a"]), &json!(2))
        );
        assert_eq!(
            turn(&json!([1]), 0, 20)["page"],
            json!({ "offset": 0, "limit": 20, "total": 1, "nextOffset": null })
        );
    }
}
