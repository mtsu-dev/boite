//! `boite mochi`: what the agent of a mochi does with its memory, its routines and its desk. Each command answers with
//! one line of JSON, which that agent reads whole.

pub mod mail;
pub mod open;
pub mod triggers;

use crate::{
    boite::{Boite, Said},
    thread, usage,
};
use anyhow::{Context, Error, Result, bail};
use api::{
    MochiId,
    mochis::{
        self, GetParams, NewSession, NewSessionParams, PutOnDesk, Snapshot, Tell, TellParams, WatchParams, When, Who,
    },
    notebooks::{
        Hit, List, Note, NoteParams, Notebook, Placement, Read, ReadParams, Recall, RecallParams, Source, Speaker,
        Write, WriteParams,
    },
    remote::{Leave, LeaveParams},
    routines::{self, Checkpoints, CheckpointsParams, Remove, RoutineParams, Schedule},
};
use boite_core::typed;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const EVENT: &str = "mochi event needs a mochi and the text: boite mochi event <mochi> [--key <key>] <text>";
const WAKES: &str =
    "It wakes the mochi once its thread is free; a later event with the same key replaces it until then.";
const ROUTINE: &str = "a routine id (boite mochi routines lists them)";

fn who(boite: &Boite) -> Result<Who> {
    Ok(Who { thread_id: Some(boite.thread()?), agent_id: None })
}

/// The mochi that asks, and what is known of it alone. A command that could refuse its words asks for this first: an
/// agent that is no mochi has nothing to put right in them.
async fn own(boite: &Boite) -> Result<(MochiId, Snapshot)> {
    let asked = GetParams { thread_id: Some(boite.thread()?), ..GetParams::default() };
    let snapshot = boite.call::<mochis::Get>(asked).await?;
    let id = snapshot.profiles.first().context("this thread is not a mochi's")?.id;
    Ok((id, snapshot))
}

fn whole(value: &impl Serialize) -> Result<Said> {
    Said::new([serde_json::to_string(value)?], value)
}

/// The same, without the fields that have nothing to tell.
fn told(mut value: Value) -> Result<Said> {
    if let Some(fields) = value.as_object_mut() {
        fields.retain(|_, field| !field.is_null());
    }
    whole(&value)
}

/// What a command that reads its own options was given: these, and the words left of them, which are its text.
struct Typed {
    options: BTreeMap<&'static str, String>,
    words: Vec<String>,
}

impl Typed {
    /// `valued` are the options that a value follows, with what that is, and `alone` those that nothing does.
    fn read(boite: &Boite, from: usize, valued: &[(&'static str, &str)], alone: &[&'static str]) -> Result<Self> {
        let (called, mut typed) = (&boite.called, boite.args.words.iter().skip(from).peekable());
        let (mut options, mut words) = (BTreeMap::new(), vec![]);
        while let Some(word) = typed.next() {
            if let Some(option) = alone.iter().find(|option| *option == word) {
                options.insert(*option, String::new());
            } else if let Some((option, what)) = valued.iter().find(|(option, _)| option == word) {
                let value = typed.next_if(|value| !value.starts_with("--") && !value.trim().is_empty());
                options
                    .insert(*option, value.with_context(|| format!("{called} {word} needs a value: {what}"))?.clone());
            } else {
                words.push(word.clone());
            }
        }
        Ok(Self { options, words })
    }

    fn has(&self, option: &str) -> bool {
        self.options.contains_key(option)
    }

    fn take(&mut self, option: &str) -> Option<String> {
        self.options.remove(option)
    }

    fn text(&self) -> String {
        self.words.join(" ").trim().into()
    }
}

/// The memory with the names of the notebooks, or one of these.
pub async fn memory(boite: Boite) -> Result<Said> {
    let mut typed = Typed::read(&boite, 0, &[("--domain", "the name of a notebook")], &[])?;
    if !typed.words.is_empty() {
        bail!("mochi memory takes only --domain <name>, not {}", json!(typed.text()));
    }
    let who = who(&boite)?;
    if let Some(name) = typed.take("--domain") {
        let read = boite.call::<Read>(ReadParams { who, name }).await?;
        let Notebook { path, characters, .. } = read.notebook;
        return whole(&json!({ "notebook": path, "characters": characters, "text": read.text }));
    }
    let agent_id = Some(own(&boite).await?.0);
    let brain = boite.call::<mochis::GetBrain>(Who { agent_id, ..who }).await?;
    let shelf = boite.call::<List>(who).await?.notebooks;
    let line = |Notebook { name, characters, about, .. }: &Notebook| {
        let about = if about.is_empty() { String::new() } else { format!(": {about}") };
        format!("{name}, {characters} characters{about}")
    };
    let notebooks = Some(shelf.iter().map(line).collect::<Vec<_>>()).filter(|all| !all.is_empty());
    let memory = format!("{}/MEMORY.md", brain.path);
    told(json!({ "memory": memory, "text": brain.memory, "notebooks": notebooks }))
}

pub async fn remember(boite: Boite) -> Result<Said> {
    let takes = [
        ("--domain", "the name of a notebook"),
        ("--about", "what a new notebook covers"),
        ("--replace", "the start of the line to replace"),
        ("--section", "the title of a heading"),
    ];
    let mut typed = Typed::read(&boite, 0, &takes, &[])?;
    let (who, text) = (who(&boite)?, typed.text());
    if text.is_empty() {
        bail!("mochi remember needs the fact to note");
    }
    let (replace, section, about) = (typed.take("--replace"), typed.take("--section"), typed.take("--about"));
    let place = Placement { replace: replace.clone(), section: section.clone() };
    let asked = text.clone();
    if let Some(name) = typed.take("--domain") {
        let noted = boite.call::<Write>(WriteParams { who, name, text: asked, place, about }).await?;
        let Notebook { path, characters, .. } = noted.text.notebook;
        return told(json!({
            "noted": text, "notebook": path, "created": noted.created.then_some(true), "replaced": replace,
            "section": section, "characters": characters,
        }));
    }
    if about.is_some() {
        bail!("mochi remember --about says what a new notebook covers: name it with --domain");
    }
    let brain = boite.call::<Note>(NoteParams { who, text: asked, place }).await?;
    // The core puts the fact at the end when the file has no such heading.
    let section = section.map(|section| match has_heading(&brain.memory, &section) {
        true => section,
        false => format!("no heading {}: noted at the end", json!(section)),
    });
    told(json!({
        "noted": text, "replaced": replace, "section": section, "memory": format!("{}/MEMORY.md", brain.path),
        "characters": brain.memory.encode_utf16().count(),
    }))
}

fn has_heading(memory: &str, title: &str) -> bool {
    let own = |line: &str| line.trim_matches(|it: char| it == '#' || it.is_whitespace()).to_lowercase();
    let is_heading = |line: &&str| {
        let marks = line.len() - line.trim_start_matches('#').len();
        (1..=6).contains(&marks) && line[marks..].starts_with(char::is_whitespace)
    };
    memory.lines().filter(is_heading).any(|line| own(line) == own(title))
}

pub async fn recall(boite: Boite) -> Result<Said> {
    let mut typed = Typed::read(&boite, 0, &[("--limit", "how many excerpts")], &[])?;
    let query = typed.text();
    if query.is_empty() {
        bail!("mochi recall needs words to look for");
    }
    let limit = typed.take("--limit").map(|limit| limit.parse().ok().filter(|limit| *limit > 0));
    let limit = limit.map(|limit| limit.context("mochi recall --limit needs a whole number")).transpose()?;
    let found = boite.call::<Recall>(RecallParams { who: who(&boite)?, query, limit }).await?;
    told(json!({
        "query": found.query,
        "hits": found.hits.iter().map(hit).collect::<Vec<_>>(),
        "more": (found.more > 0).then(|| format!("{} more: --limit or more words", found.more)),
        "none": found.hits.is_empty().then_some("nothing found, which proves nothing: try another word"),
    }))
}

fn hit(Hit { source, r#where, title, role, at, snippet, .. }: &Hit) -> String {
    let place = match source {
        Source::Notebook => format!("notebook {where}", where = r#where),
        Source::Archive => "older notes".into(),
        Source::Conversation if *role == Some(Speaker::User) => "earlier conversation (asked)".into(),
        Source::Conversation => "earlier conversation (you answered)".into(),
        Source::Desk => {
            let title = title.iter().filter(|title| !title.is_empty());
            let title = title.map(|title| format!(" {}", json!(title.chars().take(60).collect::<String>())));
            format!("desk thread {where}{}", title.collect::<String>(), where = r#where)
        }
    };
    format!("{} {place}: {snippet}", at.map_or("undated".into(), |at| at.iso()[..10].to_string()))
}

pub async fn routines(boite: Boite) -> Result<Said> {
    whole(&own(&boite).await?.1.routines)
}

/// What the last run of each routine apart left, or the last ones of one routine, by its id or its name.
pub async fn checkpoints(boite: Boite) -> Result<Said> {
    let named = boite.args.words.join(" ");
    let named = Some(named.trim()).filter(|named| !named.is_empty());
    let routine_id = match named {
        Some(named) => {
            let routines = own(&boite).await?.1.routines;
            let is_it = |one: &&routines::Routine| one.name.to_lowercase() == named.to_lowercase();
            let found = routines.iter().find(|one| one.id.to_string() == named).or_else(|| routines.iter().find(is_it));
            let id = found.map(|one| one.id).or_else(|| named.parse().ok());
            Some(id.with_context(|| format!("no routine {named}; boite mochi routines lists yours"))?)
        }
        None => None,
    };
    whole(&boite.call::<Checkpoints>(CheckpointsParams { who: who(&boite)?, routine_id }).await?)
}

/// What a routine is made of. An edit keeps what it leaves out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Planned {
    id: Option<String>,
    expected_revision: Option<u64>,
    name: Option<String>,
    prompt: Option<String>,
    schedule: Option<Value>,
    enabled: Option<bool>,
    #[serde(default, deserialize_with = "api::rules::given")]
    check: Option<Option<String>>,
    apart: Option<bool>,
}

pub async fn schedule(boite: Boite) -> Result<Said> {
    let typed: Planned = json_of(&boite)?;
    let (agent_id, snapshot) = own(&boite).await?;
    let known = match &typed.id {
        Some(id) => {
            let found = snapshot.routines.into_iter().find(|routine| routine.id.to_string() == *id);
            Some(found.with_context(|| format!("mochi schedule: no routine {id}; boite mochi routines lists yours"))?)
        }
        None => None,
    };
    // One that ran its only time was switched off by that: a new time is what it needs to run again.
    let is_spent = known.as_ref().is_some_and(|known| {
        let is_once = matches!(known.schedule, Schedule::Once { .. });
        is_once && known.next_at.is_none() && known.last_scheduled_at.is_some()
    });
    let is_rearmed = is_spent && typed.schedule.is_some();
    let known_schedule = known.as_ref().map(|known| json!(known.schedule));
    let of = |field: fn(&routines::Routine) -> &String| known.as_ref().map(|known| field(known).clone());
    let value = json!({
        "agentId": agent_id,
        "name": typed.name.or_else(|| of(|known| &known.name)).unwrap_or_default(),
        "prompt": typed.prompt.or_else(|| of(|known| &known.prompt)).unwrap_or_default(),
        "schedule": typed.schedule.or(known_schedule),
        "enabled": typed.enabled.unwrap_or(is_rearmed || known.as_ref().is_none_or(|known| known.enabled)),
        "nextAt": null, "lastTurnId": null, "lastScheduledAt": null,
        "check": typed.check.unwrap_or_else(|| known.as_ref().and_then(|known| known.check.clone())),
        "apart": typed.apart.unwrap_or_else(|| known.as_ref().is_some_and(|known| known.apart == Some(true))),
    });
    let asked = routines::SaveParams {
        id: known.as_ref().map(|known| known.id),
        expected_revision: known.map(|known| typed.expected_revision.unwrap_or(known.revision)),
        thread_id: Some(boite.thread()?),
        value: serde_json::from_value(value)?,
    };
    whole(&boite.call::<routines::Save>(asked).await?)
}

/// The object that was typed after a command, with or without quotes around it.
fn json_of<T: for<'de> Deserialize<'de>>(boite: &Boite) -> Result<T> {
    let typed = serde_json::from_str::<Value>(&boite.args.words.join(" ")).ok().filter(Value::is_object);
    let typed = typed.with_context(|| format!("{} needs a JSON object", boite.called))?;
    typed::read(&typed).map_err(Error::msg)
}

pub async fn unschedule(boite: Boite) -> Result<Said> {
    let id = boite.word(0, ROUTINE)?;
    own(&boite).await?;
    let routine_id = id.parse().ok().with_context(|| format!("no routine {id}; boite mochi routines lists yours"))?;
    whole(&boite.call::<Remove>(RoutineParams { routine_id, thread_id: Some(boite.thread()?) }).await?)
}

pub async fn watch(boite: Boite) -> Result<Said> {
    put_on_desk(boite, true).await
}

pub async fn unwatch(boite: Boite) -> Result<Said> {
    put_on_desk(boite, false).await
}

async fn put_on_desk(boite: Boite, watched: bool) -> Result<Said> {
    let typed = boite.word(0, "a thread id")?;
    let thread::Target { id, machine } = thread::target(&boite, typed)?;
    let asked = WatchParams { who: who(&boite)?, watch_thread_id: id, watched, machine };
    match boite.call::<PutOnDesk>(asked).await? {
        Some(watch) => whole(&watch),
        None => whole(&json!({ "unwatched": typed })),
    }
}

pub async fn notice(boite: Boite) -> Result<Said> {
    let (text, access) = (boite.args.words.join(" "), boite.args.own("--access"));
    if text.trim().is_empty() {
        bail!("mochi notice needs the text to send");
    }
    own(&boite).await?;
    whole(&boite.call::<Leave>(LeaveParams { thread_id: boite.thread()?, text: text.trim().into(), access }).await?)
}

pub async fn new_session(boite: Boite) -> Result<Said> {
    let mut words = boite.args.words.split(|word| word == "--note");
    let stray = words.next().unwrap_or_default();
    if !stray.is_empty() {
        bail!("mochi new-session takes only --note <text>, not {}", json!(stray.join(" ")));
    }
    let note = words.next().map(|_| boite.args.words[1..].join(" ").trim().to_string());
    if note.as_ref().is_some_and(String::is_empty) {
        bail!("mochi new-session --note needs the handoff note");
    }
    let length = note.as_ref().map(|note| note.encode_utf16().count());
    let begun = boite.call::<NewSession>(NewSessionParams { who: who(&boite)?, note }).await?;
    told(json!({
        "newConversation": match begun.when {
            When::Done => "started: the next turn opens a fresh session",
            When::TurnEnd => "once this turn ends: the next turn opens a fresh session",
        },
        "handoffNote": length.map(|length| format!("{length} characters, read once by the first turn")),
        "kept": "memory, routines, desk, settings and the thread's history",
    }))
}

/// Something outside Boite tells a mochi something, through whoever runs this.
pub async fn event(boite: Boite) -> Result<Said> {
    let [agent, text @ ..] = &boite.args.words[..] else { usage!("{EVENT}") };
    if text.is_empty() {
        usage!("{EVENT}");
    }
    let asked = TellParams { agent: agent.clone(), key: boite.args.own("--key"), text: text.join(" ") };
    let told = boite.call::<Tell>(asked).await?;
    let first = format!("event: {} for {}", told.key, told.agent_id);
    Said::new([first, WAKES.into()], &told)
}

#[cfg(test)]
mod tests {
    use super::has_heading;

    #[test]
    fn a_heading_is_found_by_its_title() {
        let memory = "# Memory\n## People ##\n- # no heading\n#none";
        for (title, is_there) in [("people", true), ("## People", true), ("no heading", false), ("none", false)] {
            assert_eq!(has_heading(memory, title), is_there, "{title}");
        }
    }
}
