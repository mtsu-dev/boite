//! What an agent was asked with before the conversation itself: its instructions and its tools.
//!
//! Claude Code writes them into its file of the conversation, once for each form they had, and every request names its
//! form. The last request is near the end of a file that may have hundreds of megabytes, so it is read from there.

use super::{Kept, kept};
use crate::{
    accounts,
    attachments::in_background,
    error::{Result, refuse},
    order,
    router::Ctx,
};
use agents::Protocol;
use api::{
    Time,
    accounts::Account,
    threads::{AgentShape, Block, Shape, ShapeStatus, Sizes, Thread, ThreadParams, ToolShape},
};
use serde_json::Value;
use std::{
    cmp::Reverse,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

/// What is read at once.
const STEP: usize = 1 << 20;
/// A line longer than this is something that was said.
const LONGEST: usize = 8 << 20;
/// Forms written after the last request, of which one may still be its own.
const LATER: usize = 4;
/// The characters of a block, and of all of them, that a client is sent.
const BLOCK: usize = 32_000;
const TEXTS: usize = 200_000;
const LISTED: usize = 256;

pub async fn of(ctx: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<AgentShape> {
    let app = ctx.app;
    let (thread, account) = app.read(|view| {
        let thread = view.get::<Thread>(thread_id)?;
        let account = view.find::<Account>(thread.account_id)?;
        Ok((thread, account))
    })?;
    if app.providers.get(&thread.provider_id)?.protocol != Some(Protocol::Claude) {
        refuse!(
            { "threadId": thread_id, "field": "providerId", "expected": "a provider on the claude-sdk protocol" },
            "threads.agentShape reads Claude Code transcripts; this thread runs {}",
            thread.provider_id
        );
    }
    let session_id = thread.session_id;
    let (Some(session), Some(account)) = (session_id.clone(), account) else {
        let status = if session_id.is_none() { ShapeStatus::NoSession } else { ShapeStatus::NoTranscript };
        return Ok(AgentShape { thread_id, session_id, shape: Shape { status, ..Shape::default() } });
    };
    let home = accounts::home(app, &account)?;
    in_background(move || {
        let cwd = Path::new(&thread.cwd);
        let real = host::real(cwd).unwrap_or_else(|_| cwd.into());
        let file = kept(Protocol::Claude, &home, Some([cwd, &real])).into_iter().find(|kept| kept.session == session);
        let shape = file.map(|Kept { file, .. }| last_request(&file)).transpose()?;
        Ok(AgentShape { thread_id, session_id, shape: shape.map(shown).unwrap_or_default() })
    })
    .await
}

/// The last request of a conversation, and the form it names.
fn last_request(file: &Path) -> io::Result<(Value, Value)> {
    let (mut request, mut form, mut later) = (Value::Null, Value::Null, vec![]);
    backwards(&mut File::open(file)?, |line| {
        let line = String::from_utf8_lossy(line);
        let is_it = [r#""type":"api-request""#, r#""type":"api-request-shape""#].iter().any(|kind| line.contains(kind));
        let Some(record) = is_it.then(|| serde_json::from_str::<Value>(&line).ok()).flatten() else { return false };
        match (record["type"].as_str(), request.is_null()) {
            (Some("api-request"), true) => {
                let is_its = |form: &&Value| form["shapeHash"] == record["shapeHash"];
                form = later.iter().find(is_its).cloned().unwrap_or_default();
                request = record;
            }
            (Some("api-request-shape"), true) if later.len() < LATER => later.push(record),
            (Some("api-request-shape"), false) if request["shapeHash"] == record["shapeHash"] => form = record,
            _ => {}
        }
        !form.is_null()
    })?;
    Ok((request, form))
}

/// Gives the lines of a file from the last one on, but for those that are too long, until one is `enough`.
fn backwards(file: &mut File, mut enough: impl FnMut(&[u8]) -> bool) -> io::Result<()> {
    let mut at = file.metadata()?.len();
    // The end of a line that began before what was read. None of one that is too long.
    let mut line = Some(vec![]);
    while at > 0 {
        let mut chunk = vec![0; at.min(STEP as u64) as usize];
        at -= chunk.len() as u64;
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut chunk)?;
        let mut pieces = chunk.rsplit(|byte| *byte == b'\n').peekable();
        while let Some(piece) = pieces.next() {
            line = line.map(|end| [piece, &end].concat()).filter(|line| line.len() <= LONGEST);
            if pieces.peek().is_some() && line.replace(vec![]).is_some_and(|line| enough(&line)) {
                return Ok(());
            }
        }
    }
    if let Some(line) = line {
        enough(&line);
    }
    Ok(())
}

fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The start of a text, as much of it as there is room for.
fn cut(text: &str, room: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find(|(_, letter)| {
        units += letter.len_utf16();
        units > room
    });
    end.map_or(text, |(end, _)| &text[..end])
}

fn shown((request, form): (Value, Value)) -> Shape {
    let text = |value: &Value| value.as_str().map(String::from);
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let (asked, shape) = (&request["params"], &form["shape"]);
    let (mut omitted, mut chars, mut left) = (Sizes::default(), Sizes::default(), TEXTS);

    let mut system = vec![];
    for block in list(&shape["system"]) {
        let whole = block.as_str().or(block["text"].as_str()).unwrap_or_default();
        let long = length(whole);
        chars.system += long;
        if system.len() == LISTED {
            omitted.system += 1;
            continue;
        }
        let shown = cut(whole, BLOCK.min(left));
        left -= length(shown);
        system.push(Block { chars: long, truncated: shown.len() < whole.len(), text: shown.into() });
    }

    let tool = |tool: &Value| ToolShape {
        name: cut(tool["name"].as_str().unwrap_or("?"), 200).into(),
        description_chars: length(tool["description"].as_str().unwrap_or_default()),
        chars: length(&tool.to_string()),
    };
    let mut tools: Vec<_> = list(&shape["tools"]).iter().filter(|it| it.is_object()).map(tool).collect();
    chars.tools = tools.iter().map(|tool| tool.chars).sum();
    order::by(&mut tools, |a, b| (Reverse(a.chars), &a.name).cmp(&(Reverse(b.chars), &b.name)));
    omitted.tools = tools.split_off(tools.len().min(LISTED)).len();

    let at = request["timestamp"].as_str().and_then(|at| at.parse::<jiff::Timestamp>().ok());
    let thinking = text(&asked["thinking"]["type"]).map(|kind| match asked["thinking"]["budget_tokens"].as_u64() {
        Some(tokens) => format!("{kind} {tokens}"),
        None => kind,
    });
    Shape {
        status: if shape.is_object() { ShapeStatus::Ready } else { ShapeStatus::Unrecorded },
        version: text(&request["version"]).or_else(|| text(&form["version"])),
        at: at.map(|at| Time(at.as_millisecond())),
        model: text(&asked["model"]),
        effort: text(&asked["output_config"]["effort"]),
        thinking,
        betas: list(&asked["betas"]).iter().filter_map(text).collect(),
        max_tokens: asked["max_tokens"].as_u64(),
        system,
        tools,
        omitted,
        chars,
        estimated_tokens: (chars.system + chars.tools).div_ceil(4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn form(hash: &str, system: &[&str]) -> String {
        let tool = |name: &str, about: &str| json!({ "name": name, "description": about, "input_schema": {} });
        let tools = [tool("Small", "a"), tool("Large", &"b".repeat(500))];
        let shape =
            json!({ "system": system.iter().map(|text| json!({ "text": text })).collect::<Vec<_>>(), "tools": tools });
        format!("{}\n", json!({ "type": "api-request-shape", "shapeHash": hash, "version": "2.1.300", "shape": shape }))
    }

    fn request(hash: &str, effort: &str) -> String {
        let params = json!({ "model": "test", "betas": ["one", 2], "max_tokens": 64000, "output_config": { "effort": effort },
            "thinking": { "type": "enabled", "budget_tokens": 2048 } });
        let request = json!({ "type": "api-request", "shapeHash": hash, "timestamp": "2026-10-15T08:02:00.000Z", "params": params });
        format!("{request}\n")
    }

    fn read(name: &str, text: &str) -> Shape {
        let file = std::env::temp_dir().join(format!("boite-shape-{name}-{}.jsonl", std::process::id()));
        std::fs::write(&file, text).unwrap();
        let shape = shown(last_request(&file).unwrap());
        std::fs::remove_file(file).unwrap();
        shape
    }

    #[test]
    fn the_last_request_has_the_form_it_names() {
        let said = format!("{}\n", json!({ "type": "user", "content": "x".repeat(4000) })).repeat(520);
        let long = |most: usize| {
            format!(
                "{{\"type\":\"api-request\",\"params\":{{\"model\":\"never\",\"pad\":\"{}\"}}}}\n",
                "y".repeat(most)
            )
        };
        let quoted = format!("{}\n", json!({ "type": "user", "content": "what is \"type\":\"api-request\" here?" }));
        let forms = form("old", &["Old"]) + &form("new", &["First", "Second\nof two"]);
        let requests = request("old", "low") + &request("new", "high");
        let text = forms + &said + &requests + &quoted + &long(LONGEST) + &long(LONGEST + 3 * STEP);
        let shape = read("last", &text);
        assert_eq!((shape.status, shape.effort.as_deref()), (ShapeStatus::Ready, Some("high")));
        assert_eq!((shape.thinking.as_deref(), &*shape.betas), (Some("enabled 2048"), &["one".to_string()][..]));
        assert_eq!((shape.max_tokens, shape.at), (Some(64000), Some(Time(1_792_051_320_000))));
        assert_eq!(shape.system.iter().map(|block| &*block.text).collect::<Vec<_>>(), ["First", "Second\nof two"]);
        assert_eq!((&*shape.tools[0].name, shape.tools[0].description_chars), ("Large", 500));
        assert_eq!(shape.chars.tools, shape.tools[0].chars + shape.tools[1].chars);
        assert_eq!(shape.estimated_tokens, (shape.chars.system + shape.chars.tools).div_ceil(4));
    }

    #[test]
    fn a_long_block_is_cut_and_an_older_agent_notes_nothing() {
        let shape = read("cut", &(request("one", "low") + &form("one", &["é".repeat(BLOCK + 100).as_str()])));
        let block = &shape.system[0];
        assert_eq!((block.chars, length(&block.text), block.truncated), (BLOCK + 100, BLOCK, true));
        assert_eq!(read("older", "{\"type\":\"user\"}\n").status, ShapeStatus::Unrecorded);
    }
}
