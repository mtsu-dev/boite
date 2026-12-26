//! `boite mcp`: what the commands ask, for a program that speaks the Model Context Protocol. Its standard output is
//! that protocol and nothing else.
//!
//! The tools and the method each calls are in `mcp/tools.json`. What an agent sends names neither a method nor the
//! conversation it speaks for.

mod schema;

use crate::{
    boite::{Boite, Said},
    reach, usage,
};
use anyhow::{Context, Result, bail};
use api::core::Principal;
use client::Client;
use host::task::Task;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    thread,
};
use tokio::{
    sync::mpsc,
    time::{Duration, timeout},
};

/// The protocols it knows, the newest first.
const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// The largest message it reads, in bytes: a plan of a hundred tasks is one message.
const MESSAGE: u64 = 2 << 20;
/// The largest result it gives, and how much of a larger one.
const RESULT: usize = 256 << 10;
const PREVIEW: usize = 4000;
/// How long its answers may still take once nobody asks any more.
const LAST: Duration = Duration::from_secs(2);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tool {
    name: String,
    method: String,
    read_only: bool,
    description: String,
    input_schema: Value,
}

struct Server {
    client: Client,
    /// The conversation it speaks for.
    thread: String,
    tools: Vec<Tool>,
}

/// What is wrong with a request, by the numbers of JSON-RPC.
type Refused = (i32, String);

pub async fn run(boite: Boite) -> Result<Said> {
    if boite.args.has("--json") || !boite.args.words.is_empty() {
        usage!("boite mcp takes no positional arguments or --json");
    }
    let Some(thread) = boite.agent.filter(|_| boite.principal == Principal::Agent) else {
        bail!("boite mcp requires an authenticated thread-bound agent identity");
    };
    let tools = serde_json::from_str(include_str!("mcp/tools.json"))?;
    let server: &_ = Box::leak(Box::new(Server { client: boite.client, thread: thread.to_string(), tools }));
    let mut lines = lines();
    let mut asked = HashMap::<String, Task<()>>::new();
    while let Some(line) = lines.recv().await {
        let read = match line.context("boite mcp")? {
            Some(line) => api::json::read::<Value>(line).map_err(|error| (-32700, error.to_string())),
            None => Err((-32600, format!("a message is larger than {MESSAGE} bytes"))),
        };
        let message = match read {
            Ok(message) => message,
            Err((code, message)) => {
                say(&json!({ "jsonrpc": "2.0", "id": null, "error": { "code": code, "message": message } }));
                continue;
            }
        };
        asked.retain(|_, asked| !asked.is_finished());
        let method = message["method"].as_str().unwrap_or_default().to_string();
        match message.get("id") {
            Some(id) if !method.is_empty() => {
                let task = host::task::spawn(answer(server, id.clone(), method, message["params"].clone()));
                asked.insert(id.to_string(), task);
            }
            // Only the wait ends: what was asked of the core goes on.
            None if method == "notifications/cancelled" => {
                asked.remove(&message["params"]["requestId"].to_string()).inspect(Task::abort);
            }
            _ => {}
        }
    }
    let answers = async {
        for answer in asked.into_values() {
            let _ = answer.await;
        }
    };
    let _ = timeout(LAST, answers).await;
    Said::new([], &())
}

/// The messages that come, until there are no more. Of one that is too large, only that it came.
fn lines() -> mpsc::Receiver<io::Result<Option<Vec<u8>>>> {
    let (tell, told) = mpsc::channel(16);
    thread::spawn(move || {
        let mut input = BufReader::new(io::stdin());
        loop {
            let mut line = vec![];
            let read = match input.by_ref().take(MESSAGE).read_until(b'\n', &mut line) {
                Ok(0) => return,
                Ok(_) if line.len() as u64 == MESSAGE && !line.ends_with(b"\n") => {
                    input.skip_until(b'\n').map(|_| None)
                }
                Ok(_) if line.trim_ascii().is_empty() => continue,
                Ok(_) => Ok(Some(line)),
                Err(error) => Err(error),
            };
            let is_last = read.is_err();
            if tell.blocking_send(read).is_err() || is_last {
                return;
            }
        }
    });
    told
}

fn say(message: &Value) {
    let _ = io::stdout().write_all(format!("{message}\n").as_bytes()).and_then(|()| io::stdout().flush());
}

async fn answer(server: &'static Server, id: Value, method: String, params: Value) {
    let answer = match server.answer(&method, &params).await {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    };
    say(&answer);
}

impl Server {
    async fn answer(&self, method: &str, params: &Value) -> Result<Value, Refused> {
        match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                Ok(json!({
                    "protocolVersion": PROTOCOLS.iter().find(|known| **known == asked).unwrap_or(&PROTOCOLS[0]),
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "boite", "version": env!("CARGO_PKG_VERSION") },
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": self.tools.iter().map(Tool::told).collect::<Vec<_>>() })),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let Some(tool) = self.tools.iter().find(|tool| tool.name == name) else {
                    return Err((-32602, format!("unknown Boite MCP tool {name}")));
                };
                let input = params.get("arguments").and_then(Value::as_object).cloned().unwrap_or_default();
                let result = self.call(tool, input).await;
                let is_error = result.is_err();
                Ok(bounded(&result.unwrap_or_else(|error| json!({ "error": format!("{error:#}") })), is_error))
            }
            _ => Err((-32601, format!("Method not found: {method}"))),
        }
    }

    async fn call(&self, tool: &Tool, input: Map<String, Value>) -> Result<Value> {
        let mut params = Value::Object(input);
        schema::check(&tool.input_schema, &params, "")
            .with_context(|| format!("Invalid arguments for tool {}", tool.name))?;
        // The core gives all of these lists: their pages are cut here.
        let page = tool.is_list().then(|| {
            let mut take = |name| params.as_object_mut()?.remove(name)?.as_u64();
            (take("offset").unwrap_or(0) as usize, take("limit").unwrap_or(20) as usize)
        });
        params["threadId"] = json!(self.thread);
        // On a connection of its own, whose end is that of the wait.
        let client = if tool.name == "boite_delegate_wait" { reach::again().await? } else { self.client.clone() };
        let result = client.raw(&tool.method, &params).await.map_err(|problem| anyhow::anyhow!(problem.message))?;
        Ok(match page {
            Some((offset, limit)) => paged(&result, offset, limit),
            None => result,
        })
    }
}

impl Tool {
    fn told(&self) -> Value {
        let annotations = match self.read_only {
            true => json!({ "readOnlyHint": true, "openWorldHint": false }),
            false => json!({ "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false }),
        };
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": annotations,
        })
    }

    fn is_list(&self) -> bool {
        ["boite_projects", "boite_contacts", "boite_contact_search"].contains(&self.name.as_str())
    }
}

fn paged(all: &Value, offset: usize, limit: usize) -> Value {
    let items = [all, &all["agents"], &all["matches"]].into_iter().find_map(Value::as_array);
    let items = items.map(Vec::as_slice).unwrap_or_default();
    let end = offset.saturating_add(limit);
    json!({
        "items": items.iter().skip(offset).take(limit).collect::<Vec<_>>(),
        "unavailable": all.get("unavailable").unwrap_or(&json!([])),
        "page": {
            "offset": offset,
            "limit": limit,
            "total": items.len(),
            "nextOffset": (end < items.len()).then_some(end),
        },
    })
}

/// A result as text and as a value, or its beginning when it is too large for a model to read.
fn bounded(value: &Value, is_error: bool) -> Value {
    let result = |content: Value| {
        let mut result = json!({
            "content": [{ "type": "text", "text": content.to_string() }],
            "structuredContent": content,
        });
        if is_error {
            result["isError"] = true.into();
        }
        result
    };
    let whole = result(json!({ "result": value, "truncated": false }));
    let bytes = whole.to_string().len();
    if bytes <= RESULT {
        return whole;
    }
    result(json!({
        "truncated": true,
        "bytes": bytes,
        "maxBytes": RESULT,
        "preview": value.to_string().chars().take(PREVIEW).collect::<String>(),
        "next": "Use a smaller limit and offset/before when supported. This preview is not a complete result; \
            do not repeat mutations to recover output.",
    }))
}

#[cfg(test)]
mod tests {
    use super::{RESULT, bounded, paged};
    use serde_json::json;

    #[test]
    fn a_list_is_cut_in_pages_and_a_large_result_at_its_beginning() {
        let page = paged(&json!({ "agents": [1, 2, 3], "unavailable": ["m"] }), 1, 1);
        assert_eq!(page["items"], json!([2]));
        assert_eq!(page["unavailable"], json!(["m"]));
        assert_eq!(page["page"], json!({ "offset": 1, "limit": 1, "total": 3, "nextOffset": 2 }));
        assert_eq!(paged(&json!([1]), 0, 20)["page"]["nextOffset"], json!(null));

        let large = bounded(&json!("é".repeat(RESULT)), true);
        assert!(large.to_string().len() < RESULT && large["isError"] == json!(true));
        assert_eq!(large["structuredContent"]["truncated"], json!(true));
    }
}
