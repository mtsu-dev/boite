//! What is in a pack: its files of records, and what went wrong in them.

use super::{ABOUT, About, packed};
use crate::{App, disk::write_whole, error::Result, order, outside::moment};
use api::{Time, transcripts::Failure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader},
    path::Path,
};

pub const RECORDS: &str = ".jsonl.zst";
const FAILURES: &str = "failures.json";
/// How much of one file is told apart. The pack has all of them.
const MOST: usize = 2000;
const WORDS: usize = 400;

/// A file of records in a pack.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    /// Where it is in the folder of the pack.
    pub file: String,
    pub records: u64,
    pub first_at: Option<Time>,
}

/// What a pack has, while it is filled.
pub struct Contents {
    /// What the folder is called.
    name: String,
    sessions: Vec<Session>,
    failures: Vec<Failure>,
}

impl Contents {
    /// What a pack had until now: nothing for a new one.
    pub fn of(folder: &Path) -> Self {
        let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let about = fs::read(folder.join(ABOUT)).ok().and_then(|about| serde_json::from_slice::<About>(&about).ok());
        Self { name, sessions: about.unwrap_or_default().sessions, failures: failures(folder) }
    }

    /// Files a pack of records, in the place of what was known of it.
    pub fn add(&mut self, folder: &Path, file: String) -> Result<()> {
        let id = file.strip_suffix(RECORDS).unwrap_or(&file);
        // The files of an agent are in a folder with the name of their session.
        let id = id.split_once('/').map_or(id, |(_, id)| id).to_string();
        let (mut count, mut first_at, mut tools) = (0, None, HashMap::new());
        let mut wrong = vec![];
        for (line, record) in records(&folder.join(&file))? {
            count = line;
            let Some(record) = record else { continue };
            let at = written(&record);
            first_at = first_at.or(at);
            for (kind, tool, text) in failed(&record, &mut tools).into_iter().take(MOST - wrong.len()) {
                let (thread_id, session_id) = (self.name.clone(), id.clone());
                let text = text.trim().chars().take(WORDS).collect();
                wrong.push(Failure { thread_id, session_id, line, at, kind: kind.into(), tool, text });
            }
        }
        self.sessions.retain(|known| known.id != id);
        self.failures.retain(|known| known.session_id != id);
        self.sessions.push(Session { id, file, records: count, first_at });
        self.failures.extend(wrong);
        Ok(())
    }

    /// Writes down what the pack is about, which makes it one.
    pub fn save(mut self, folder: &Path, about: About) -> Result<()> {
        order::by_key(&mut self.sessions, |session| session.first_at.unwrap_or(about.packed_at));
        write_whole(&folder.join(FAILURES), serde_json::to_vec(&self.failures)?)?;
        let about = About { sessions: self.sessions, failures: self.failures.len(), ..about };
        Ok(write_whole(&folder.join(ABOUT), serde_json::to_vec(&about)?)?)
    }
}

/// Files a pack that another Boite made, with what it knew of it.
pub fn take_over(app: &App, name: &str, about: About, failures: Vec<Failure>) -> Result<()> {
    let contents = Contents { name: name.into(), sessions: about.sessions.clone(), failures };
    contents.save(&packed(app).join(name), about)
}

pub fn failures(folder: &Path) -> Vec<Failure> {
    let known = fs::read(folder.join(FAILURES)).ok();
    known.and_then(|known| serde_json::from_slice(&known).ok()).unwrap_or_default()
}

/// The lines of a pack with their numbers, each as the record that it is, if it is one.
pub fn records(pack: &Path) -> Result<impl Iterator<Item = (u64, Option<Value>)> + use<>> {
    let lines = BufReader::new(zstd::Decoder::new(File::open(pack)?)?).lines();
    let written = lines.map_while(Result::ok).filter(|line| !line.is_empty());
    Ok((1..).zip(written.map(|line| api::json::read(&line).ok())))
}

/// When a record was written.
pub fn written(record: &Value) -> Option<Time> {
    let ours = [&record["t"], &record["turn"]["queuedAt"], &record["message"]["createdAt"]];
    let there = || record["timestamp"].as_str().map(moment).filter(|at| *at != Time::default());
    ours.into_iter().find_map(Value::as_i64).map(Time).or_else(there)
}

/// What a record says went wrong: of what kind, with which tool, and in which words.
type Wrong = (&'static str, Option<String>, String);

/// Finds it in what Claude Code, Codex and our journal write. `tools` are the calls until here, by their ids.
fn failed(record: &Value, tools: &mut HashMap<String, String>) -> Vec<Wrong> {
    let mut wrong = vec![];
    let body = &record["payload"];
    if let (Some(call), Some(name)) = (body["call_id"].as_str(), body["name"].as_str()) {
        tools.insert(call.into(), name.into());
    }
    let called = |tools: &HashMap<String, String>, id: &Value| tools.get(id.as_str()?).cloned();
    match body["type"].as_str() {
        Some(kind) if kind.ends_with("_output") && is_failed(&body["output"]) => {
            wrong.push(("tool", called(tools, &body["call_id"]), words(&body["output"])));
        }
        Some("error") => wrong.push(("error", None, words(&body["message"]))),
        Some("stream_error") => wrong.push(("stream_error", None, words(&body["message"]))),
        Some("turn_aborted") => wrong.push(("turn_aborted", None, words(&body["reason"]))),
        Some("item_completed") => wrong.extend(item(&body["item"])),
        _ => {}
    }
    let said = &record["message"]["content"];
    for part in said.as_array().into_iter().flatten() {
        if part["type"] == "tool_use"
            && let (Some(id), Some(name)) = (part["id"].as_str(), part["name"].as_str())
        {
            tools.insert(id.into(), name.into());
        } else if part["type"] == "tool_result" && part["is_error"] == true {
            wrong.push(("tool", called(tools, &part["tool_use_id"]), words(&part["content"])));
        }
    }
    if record["isApiErrorMessage"] == true {
        wrong.push(("api", None, words(said)));
    }
    if record["type"] == "system" && (record["subtype"] == "api_error" || record["level"] == "error") {
        let why = ["content", "error", "cause"].into_iter().map(|name| &record[name]).find(|why| !why.is_null());
        wrong.push(("system", None, why.map(words).unwrap_or_default()));
    }
    if let Some(error) = record["turn"]["error"].as_str() {
        wrong.push(("turn", None, error.into()));
    }
    let is_wrong =
        |part: &&Value| part["status"] == "error" || part["status"] == "denied" || ended_badly(&part["exitCode"]);
    for part in record["parts"].as_array().into_iter().flatten().filter(is_wrong) {
        wrong.push(("tool", part["name"].as_str().map(Into::into), words(&part["output"])));
    }
    wrong
}

/// What Codex did by itself, such as a command that its tool ran: often nothing else tells that it failed.
fn item(item: &Value) -> Option<Wrong> {
    let error = &item["error"];
    let is_wrong = ended_badly(&item["exit_code"])
        || item["status"] == "failed"
        || item["status"] == "declined"
        || !(error.is_null() || *error == false || *error == "");
    let said = ["aggregated_output", "stderr", "error", "output", "status"].map(|name| words(&item[name]));
    let why = said.into_iter().find(|said| !said.trim().is_empty()).unwrap_or_default();
    is_wrong.then(|| ("item", item["type"].as_str().map(Into::into), why))
}

fn ended_badly(code: &Value) -> bool {
    code.as_i64().is_some_and(|code| code != 0)
}

/// Whether the output of a call of Codex tells of a failure, which only its words do.
fn is_failed(output: &Value) -> bool {
    let head = words(output).chars().take(WORDS).collect::<String>().to_lowercase();
    let codes = ["exit code: ", "exited with code ", r#""exit_code":"#];
    let mut codes = codes.into_iter().filter_map(|before| head.split_once(before)).map(|(_, code)| code.trim_start());
    head.starts_with("error") || codes.any(|code| code.starts_with(|first| matches!(first, '1'..='9' | '-')))
}

/// A text, or those of the parts of one.
fn words(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(parts) if parts.iter().any(|part| part["text"].is_string()) => {
            parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n")
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What goes wrong in these lines, one after the other.
    fn of(lines: &[Value]) -> Vec<Wrong> {
        let mut tools = HashMap::new();
        lines.iter().flat_map(|line| failed(line, &mut tools)).collect()
    }

    #[test]
    fn each_agent_says_in_its_own_way_what_went_wrong() {
        let call = json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": "a", "name": "Bash" }] } });
        let result = |is_error| {
            let part =
                json!({ "type": "tool_result", "tool_use_id": "a", "is_error": is_error, "content": "no such file" });
            json!({ "type": "user", "message": { "content": [part] } })
        };
        let api =
            json!({ "isApiErrorMessage": true, "message": { "content": [{ "type": "text", "text": "overloaded" }] } });
        let tool = Some("Bash".to_string());
        assert_eq!(
            of(&[call, result(false), result(true), api]),
            [("tool", tool, "no such file".into()), ("api", None, "overloaded".into())]
        );

        let body = |body: Value| json!({ "type": "response_item", "payload": body });
        let output =
            |id: &str, output: &str| body(json!({ "type": "function_call_output", "call_id": id, "output": output }));
        let wrapped = json!({ "output": "gone", "metadata": { "exit_code": 9 } }).to_string();
        let ran = |mut item: Value| {
            item["type"] = "command_execution".into();
            json!({ "type": "event_msg", "payload": { "type": "item_completed", "item": item } })
        };
        let lines = [
            body(json!({ "type": "function_call", "call_id": "b", "name": "shell" })),
            output("b", "Exit code: 0\nerror: only a word"),
            output("b", "Exit code: 2"),
            output("c", &wrapped),
            json!({ "type": "event_msg", "payload": { "type": "turn_aborted", "reason": "interrupted" } }),
            ran(json!({ "exit_code": 0, "status": "completed", "aggregated_output": "fine", "error": null })),
            ran(json!({ "exit_code": 101, "status": "failed", "aggregated_output": "", "stderr": "no such crate" })),
            ran(json!({ "status": "declined" })),
        ];
        let shell = Some("shell".to_string());
        let expected = [
            ("tool", shell, "Exit code: 2".into()),
            ("tool", None, wrapped.clone()),
            ("turn_aborted", None, "interrupted".into()),
            ("item", Some("command_execution".into()), "no such crate".into()),
            ("item", Some("command_execution".into()), "declined".into()),
        ];
        assert_eq!(of(&lines), expected);

        let call = |name: &str, status: &str, output: &str| json!({ "type": "tool", "name": name, "status": status, "output": output });
        let mut ended = call("Bash", "done", "2 tests failed");
        ended["exitCode"] = 1.into();
        let parts = json!([
            call("Edit", "error", "stale"),
            call("Write", "denied", "not there"),
            call("Read", "done", "all"),
            ended,
            { "type": "text" }
        ]);
        let ours =
            [json!({ "k": "turn", "turn": { "error": "it stopped" } }), json!({ "k": "message", "parts": parts })];
        let of_a = |name: &str, why: &str| ("tool", Some(name.into()), why.into());
        let expected = [
            ("turn", None, "it stopped".into()),
            of_a("Edit", "stale"),
            of_a("Write", "not there"),
            of_a("Bash", "2 tests failed"),
        ];
        assert_eq!(of(&ours), expected);
    }
}
