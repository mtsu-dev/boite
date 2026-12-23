//! What Claude Code sent before the conversation itself, which it writes beside it in its own file since 2.1.300: one
//! record a request, and one for each different prompt and set of tools, which the requests name by its hash.

use crate::{
    App, accounts,
    attachments::in_background,
    error::{Error, Result},
    outside,
    router::Ctx,
};
use agents::Protocol;
use api::{
    Time,
    accounts::Account,
    threads::{AgentShape, Block, ShapeStatus, Sizes, Thread, ThreadParams, ToolShape},
};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::HashMap,
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::Path,
};

/// A longer line is part of what was said.
const LINE: u64 = 8 << 20;
/// The characters shown of one block, and of all of them.
const BLOCK: usize = 32_000;
const TEXT: usize = 200_000;
/// The blocks and the tools that are listed.
const ITEMS: usize = 256;
const BETAS: usize = 64;

pub(super) async fn get(ctx: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<AgentShape> {
    let app = ctx.app;
    let thread = app.read(|view| view.get::<Thread>(thread_id))?;
    if app.providers.get(&thread.provider_id)?.protocol != Some(Protocol::Claude) {
        let message =
            format!("threads.agentShape reads Claude Code transcripts; this thread runs {}", thread.provider_id);
        let expected = "a provider on the claude-sdk protocol";
        return Err(Error::Because(
            message,
            json!({ "threadId": thread_id, "field": "providerId", "expected": expected }),
        ));
    }
    let Some(session) = thread.session_id.clone() else { return Ok(empty(&thread, ShapeStatus::NoSession)) };
    in_background(move || {
        let Some(file) = file(app, &thread, &session)? else { return Ok(empty(&thread, ShapeStatus::NoTranscript)) };
        Ok(shape(&thread, &read(file)?))
    })
    .await
}

fn file(app: &'static App, thread: &Thread, session: &str) -> Result<Option<File>> {
    let account = app.read(|view| view.get::<Account>(thread.account_id))?;
    let home = accounts::home(app, &account)?;
    let folder = Path::new(&thread.cwd);
    let real = folder.canonicalize().unwrap_or_else(|_| folder.into());
    let kept = outside::kept(Protocol::Claude, &home, Some([folder, &real]));
    Ok(kept.into_iter().find(|kept| kept.session == session).and_then(|kept| File::open(kept.file).ok()))
}

fn empty(thread: &Thread, status: ShapeStatus) -> AgentShape {
    AgentShape { status, ..shape(thread, &Records::default()) }
}

/// The last request, and what every one before it may have named.
#[derive(Default)]
struct Records {
    request: Value,
    shapes: HashMap<String, Value>,
}

fn read(file: impl Read) -> io::Result<Records> {
    let (mut file, mut line, mut found) = (BufReader::with_capacity(1 << 20, file), vec![], Records::default());
    while (&mut file).take(LINE).read_until(b'\n', &mut line)? > 0 {
        if line.len() as u64 == LINE && !line.ends_with(b"\n") {
            file.skip_until(b'\n')?;
        } else if let Some(record) = record(&line) {
            match (record["type"].as_str(), record["shapeHash"].as_str()) {
                (Some("api-request"), _) => found.request = record,
                (Some("api-request-shape"), Some(hash)) => drop(found.shapes.insert(hash.into(), record)),
                _ => {}
            }
        }
        line.clear();
    }
    Ok(found)
}

/// A line is read only if it says that it is one of the two.
fn record(line: &[u8]) -> Option<Value> {
    let line = str::from_utf8(line).ok()?;
    line.contains(r#""type":"api-request"#).then(|| serde_json::from_str(line).ok())?
}

fn shape(thread: &Thread, Records { request, shapes }: &Records) -> AgentShape {
    let record = request["shapeHash"].as_str().and_then(|hash| shapes.get(hash)).unwrap_or(&Value::Null);
    let (params, sent) = (&request["params"], &record["shape"]);
    let string = |value: &Value| value.as_str().map(String::from);
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let how = string(&params["thinking"]["type"]);
    let (mut chars, mut omitted, mut left) = (Sizes::default(), Sizes::default(), TEXT);
    let (mut system, mut tools) = (vec![], vec![]);
    for block in list(&sent["system"]) {
        let text = block.as_str().or_else(|| block["text"].as_str()).unwrap_or_default();
        let whole = size(text);
        chars.system += whole;
        if system.len() == ITEMS {
            omitted.system += 1;
            continue;
        }
        let kept = text.chars().take(BLOCK.min(left)).collect::<String>();
        let truncated = kept.len() < text.len();
        left = left.saturating_sub(size(&kept));
        system.push(Block { chars: whole, text: kept, truncated });
    }
    for tool in list(&sent["tools"]).iter().filter(|tool| tool.is_object()) {
        let whole = size(&tool.to_string());
        chars.tools += whole;
        let name = tool["name"].as_str().unwrap_or("?").chars().take(200).collect();
        tools.push(ToolShape { name, description_chars: tool["description"].as_str().map_or(0, size), chars: whole });
    }
    tools.sort_by(|a, b| (Reverse(a.chars), &a.name).cmp(&(Reverse(b.chars), &b.name)));
    omitted.tools = tools.len().saturating_sub(ITEMS);
    tools.truncate(ITEMS);
    AgentShape {
        thread_id: thread.id,
        session_id: thread.session_id.clone(),
        status: if sent.is_object() { ShapeStatus::Ready } else { ShapeStatus::Unrecorded },
        version: string(&request["version"]).or_else(|| string(&record["version"])),
        at: request["timestamp"]
            .as_str()
            .and_then(|at| at.parse::<jiff::Timestamp>().ok())
            .map(|at| Time(at.as_millisecond())),
        model: string(&params["model"]),
        effort: string(&params["output_config"]["effort"]),
        thinking: how.map(|how| match params["thinking"]["budget_tokens"].as_u64() {
            Some(budget) => format!("{how} {budget}"),
            None => how,
        }),
        betas: list(&params["betas"]).iter().filter_map(string).take(BETAS).collect(),
        max_tokens: params["max_tokens"].as_u64(),
        system,
        tools,
        omitted,
        chars,
        estimated_tokens: (chars.system + chars.tools).div_ceil(4),
    }
}

/// As the clients count: a letter beyond the first plane is two.
fn size(text: &str) -> usize {
    text.encode_utf16().count()
}
