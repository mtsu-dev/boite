//! Reads what Antigravity writes down of its conversations, for its codec, which [wants to know](Look) what the protocol
//! does not say. Of the files of Claude Code it reads the [last costs](bill).
//!
//! The layout is that of agy 1.5.11. A file that is a link, too large, or not what it should be proves nothing.

use crate::{accounts::share::usual, outside::claude_file};
use agents::{Look, Seen, Session, Step};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeSet, HashSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The kinds of a step that say how a prompt ended.
const FAILED: i64 = 17;
const ANSWERED: i64 = 15;
/// How much of an error is read, of a record, and of the end of a transcript.
const ERROR: usize = 16_384;
const RECORD: u64 = 1024 * 1024;
const TAIL: u64 = 64 * 1024;
/// How many files a folder may have, how many children are followed, and how many messages of each are read.
const FILES: usize = 4096;
const CHILDREN: usize = 64;
const MESSAGES: usize = 256;

/// `home` is the folder of the account, when it has one of its own.
pub fn look(home: Option<&str>, look: &Look) -> Seen {
    let Some(home) = home.map(PathBuf::from).or_else(|| usual("GEMINI_HOME")) else { return Seen::Nothing };
    let Ok(home) = host::real(home) else { return Seen::Nothing };
    let found = match look {
        Look::LastStep { conversation, after } => last_step(&home, conversation, *after).map(Seen::LastStep),
        Look::Children { conversation, calls } => children(&home, conversation, calls),
    };
    found.unwrap_or(Seen::Nothing)
}

fn is_name(id: &str, longest: usize, more: &str) -> bool {
    let is_one = |it: char| it.is_ascii_alphanumeric() || more.contains(it);
    (1..=longest).contains(&id.len()) && id.chars().all(is_one)
}

/// What is at `inside`, when nothing on the way there is a link.
fn real(home: &Path, inside: &str) -> Option<(PathBuf, fs::Metadata)> {
    let (mut path, mut found) = (home.to_path_buf(), None);
    for part in inside.split('/') {
        path.push(part);
        found = Some(fs::symlink_metadata(&path).ok().filter(|about| !about.is_symlink())?);
    }
    Some((path, found?))
}

fn last_step(home: &Path, conversation: &str, after: Option<i64>) -> Option<Step> {
    if !is_name(conversation, 128, "-_") {
        return None;
    }
    let Some((path, about)) = real(home, &format!("antigravity-acp/conversations/{conversation}.db")) else {
        // It is written with the first answer.
        return Some(Step::default());
    };
    if !about.is_file() {
        return None;
    }
    let base = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    base.busy_timeout(Duration::ZERO).ok()?;
    let has_steps = "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'steps'";
    if base.query_row(has_steps, [], |_| Ok(())).optional().ok()?.is_none() {
        return Some(Step::default());
    }
    let sql = format!(
        "SELECT idx, step_type, CASE WHEN step_type = {FAILED} THEN CAST(substr(step_payload, 1, {ERROR}) AS BLOB) END
           FROM steps WHERE idx > ?1 ORDER BY idx DESC LIMIT 1"
    );
    let row = base.query_row(&sql, [after.unwrap_or(-1)], |row| {
        let error = row.get::<_, Option<Vec<u8>>>(2)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let kind = row.get::<_, i64>(1)?;
        let error = error.or_else(|| (kind == FAILED).then(String::new));
        Ok(Step { at: Some(row.get(0)?), error, answered: kind == ANSWERED })
    });
    row.optional().ok().map(Option::unwrap_or_default)
}

/// Where a conversation keeps what it tells of itself.
fn of(conversation: &str, rest: &str) -> String {
    format!("antigravity-acp/brain/{conversation}/.system_generated/{rest}")
}

fn record(home: &Path, inside: &str) -> Option<Map<String, Value>> {
    let (path, about) = real(home, inside)?;
    let text = (about.is_file() && about.len() <= RECORD).then(|| fs::read(path).ok())??;
    serde_json::from_slice(&text).ok()
}

/// The names of the records of a folder, without `.json`: the newest `most`, or the oldest.
fn records(home: &Path, inside: &str, most: usize, newest: bool) -> Option<Vec<String>> {
    let Some((path, _)) = real(home, inside) else { return Some(vec![]) };
    let entries = fs::read_dir(path).ok()?.filter_map(|entry| {
        let entry = entry.ok()?;
        let name = entry.file_name().to_str()?.strip_suffix(".json")?.to_string();
        let at = entry.metadata().and_then(|about| about.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        (name != "read").then_some((at, name))
    });
    let mut entries: Vec<_> = entries.collect();
    if entries.len() > FILES {
        return None;
    }
    entries.sort();
    if newest {
        entries.reverse();
    }
    entries.truncate(most);
    Some(entries.into_iter().map(|(_, name)| name).collect())
}

/// The messages of a conversation, by their names.
fn inbox(home: &Path, conversation: &str, newest: bool) -> Option<Vec<(String, Map<String, Value>)>> {
    let folder = of(conversation, "messages");
    let names = records(home, &folder, MESSAGES, newest)?;
    names.into_iter().map(|name| Some((name.clone(), record(home, &format!("{folder}/{name}.json"))?))).collect()
}

/// The agents that `calls` of a conversation started, and which of them still work.
fn children(home: &Path, conversation: &str, calls: &[String]) -> Option<Seen> {
    if !is_name(conversation, 64, "-") || calls.is_empty() {
        return None;
    }
    let folder = of(conversation, "subagents");
    let names: Vec<_> = records(home, &folder, CHILDREN, true)?.into_iter().filter(|id| is_name(id, 64, "-")).collect();
    if names.is_empty() {
        return None;
    }
    let letters = inbox(home, conversation, true)?;
    let reported: HashSet<_> = letters.iter().filter_map(|(_, letter)| letter.get("sender")?.as_str()).collect();
    let silent = silent(home, conversation);
    let (mut launched, mut at_work) = (0, BTreeSet::new());
    for child in names {
        // The first message a child gets is the call that started it.
        let is_ours =
            |letter: &Map<String, Value>| launcher(letter, conversation).is_some_and(|call| calls.contains(&call));
        if !inbox(home, &child, false).is_some_and(|inbox| inbox.iter().any(|(_, letter)| is_ours(letter))) {
            continue;
        }
        launched += 1;
        if reported.contains(&*child) || silent.contains(&child) {
            continue;
        }
        let Some(about) = record(home, &format!("{folder}/{child}.json")) else { continue };
        if about.get("state").is_none_or(|state| state != "SUBAGENT_STATE_KILLED") {
            let name = about.get("name").and_then(Value::as_str).filter(|name| !name.is_empty());
            at_work.insert(name.map_or_else(|| child.clone(), |name| format!("{name} ({child})")));
        }
    }
    // An answer that failed leaves the message it was for as the last thing that happened.
    let has_failed = || last_step(home, conversation, None).is_some_and(|step| step.error.is_some());
    let owes_answer = launched > 0 && owes(home, conversation, &letters) && !has_failed();
    Some(Seen::Children { launched, at_work, owes_answer })
}

/// The call that started a child, by the message that its parent sent it.
fn launcher(letter: &Map<String, Value>, parent: &str) -> Option<String> {
    let tool = letter.get("sourceMetadata")?.get("tool")?;
    let is_its = letter.get("sender")? == parent && tool.get("conversationId").is_none_or(|of| of == parent);
    let call = tool.get("toolCall")?;
    let starts = ["invoke_subagent", "swarm"].iter().any(|name| call["name"] == *name);
    call["id"].as_str().filter(|_| is_its && starts).map(Into::into)
}

/// The workers of a swarm that will say nothing by themselves: those that were killed, or that wait to be spoken to.
fn silent(home: &Path, conversation: &str) -> HashSet<String> {
    let members = record(home, &of(conversation, "swarm/members.json")).and_then(|mut roster| roster.remove("members"));
    let is_silent = |member: &&Value| {
        member["desired_state"] == "KILLED"
            || member["phase"] == "KILLED"
            || member["wake_mode"] == "mentions"
            || member["wake_mode"] == "anything"
    };
    let members = members.as_ref().and_then(Value::as_object).into_iter().flat_map(Map::values).filter(is_silent);
    members.filter_map(|member| member["conversation_id"].as_str().map(Into::into)).collect()
}

/// Whether a child came back to the conversation, which has not answered yet: the message is not read, or it is the last
/// thing that happened.
fn owes(home: &Path, conversation: &str, letters: &[(String, Map<String, Value>)]) -> bool {
    let read = of(conversation, "messages/read.json");
    let receipts = record(home, &read).or_else(|| real(home, &read).is_none().then(Map::new));
    let is_unread = |(name, letter): &(String, Map<String, Value>)| {
        let was_read = |id: &str| receipts.as_ref().is_none_or(|read| read.get(id) == Some(&Value::Bool(true)));
        let by_id = letter.get("id").and_then(Value::as_str).is_some_and(was_read);
        !was_read(name) && !by_id && letter.get("priority").is_some_and(|it| it == "MESSAGE_PRIORITY_HIGH")
    };
    if letters.iter().any(is_unread) {
        return true;
    }
    let last = last_line(home, &of(conversation, "logs/transcript.jsonl"));
    last.filter(|step| step["type"] == "SYSTEM_MESSAGE").is_some_and(|step| {
        step["content"].as_str().is_none_or(|said| {
            said.contains("priority=MESSAGE_PRIORITY_HIGH") || !said.contains("priority=MESSAGE_PRIORITY_LOW")
        })
    })
}

/// What Claude Code wrote last of all that a conversation cost it, which it does as its process ends.
pub fn bill(session: &Session, conversation: &str) -> Option<Value> {
    let home = session.home.as_ref().map(PathBuf::from).or_else(|| usual("CLAUDE_CONFIG_DIR"))?;
    let file = claude_file(&home, Path::new(&session.cwd), conversation)?;
    let (end, _) = end_of(&file, fs::metadata(&file).ok()?.len())?;
    end.lines()
        .rev()
        .filter(|line| line.contains(r#""cost-state""#))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        // A copy may have that of the session it was made of.
        .find(|it| it["type"] == "cost-state" && it["sessionId"].as_str().is_none_or(|own| own == conversation))
}

/// The end of a file this long, and where it starts.
fn end_of(path: &Path, length: u64) -> Option<(String, u64)> {
    let start = length.saturating_sub(TAIL);
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut end = vec![];
    file.take(TAIL).read_to_end(&mut end).ok()?;
    Some((String::from_utf8_lossy(&end).into_owned(), start))
}

fn last_line(home: &Path, inside: &str) -> Option<Value> {
    let (path, about) = real(home, inside).filter(|(_, about)| about.is_file())?;
    let (end, start) = end_of(&path, about.len())?;
    let mut lines = end.lines().map(str::trim).filter(|line| !line.is_empty()).rev();
    let last = lines.next()?;
    // The first one read may be the end of a longer one.
    (start == 0 || lines.next().is_some()).then(|| serde_json::from_str(last).ok())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{env, process};

    #[test]
    fn an_answer_that_failed_is_not_waited_for() {
        let home = env::temp_dir().join(format!("boite-look-{}", process::id()));
        let all = home.join("antigravity-acp");
        let write = |file: &str, what: Value| {
            fs::create_dir_all(all.join(file).parent().unwrap()).unwrap();
            fs::write(all.join(file), what.to_string()).unwrap();
        };
        let (parent, child) = ("brain/parent/.system_generated", "brain/child/.system_generated");
        let call = json!({ "tool": { "toolCall": { "id": "call", "name": "swarm" } } });
        write(&format!("{parent}/subagents/child.json"), json!({ "state": "SUBAGENT_STATE_RUNNING" }));
        write(&format!("{child}/messages/first.json"), json!({ "sender": "parent", "sourceMetadata": call }));
        write(&format!("{parent}/messages/found.json"), json!({ "sender": "child" }));
        write(&format!("{parent}/logs/transcript.jsonl"), json!({ "type": "SYSTEM_MESSAGE", "content": "It is full" }));
        let waits = || {
            let wanted = Look::Children { conversation: "parent".into(), calls: vec!["call".into()] };
            let Seen::Children { launched: 1, at_work, owes_answer } = look(home.to_str(), &wanted) else { panic!() };
            assert!(at_work.is_empty());
            owes_answer
        };
        fs::create_dir_all(all.join("conversations")).unwrap();
        let steps = Connection::open(all.join("conversations/parent.db")).unwrap();
        steps
            .execute_batch("CREATE TABLE steps (idx, step_type, step_payload); INSERT INTO steps VALUES (1, 9, NULL)")
            .unwrap();
        assert!(waits());
        steps.execute("INSERT INTO steps VALUES (2, 17, 'No quota')", []).unwrap();
        assert!(!waits());
        drop(steps);
        fs::remove_dir_all(home).unwrap();
    }
}
