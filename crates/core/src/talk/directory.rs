//! The conversations an agent finds: those it may write to, those put away that it may bring back, and those where
//! something was said.

use super::{OUT_OF_REACH, are_near, hidden, letter::agent, reach, too_far};
use crate::{
    error::{Result, refuse},
    messages, projects, search,
    store::{Db, Tx, View},
    team, threads, words,
};
use api::{
    ThreadId, Time,
    letters::{HERE, Mode},
    messages::{Part, Text},
    talk::{Archived, Config, Contact, Match, Named, UnarchiveParams},
    threads::{ArchiveParams, Thread, ThreadParams},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

/// How many conversations a list has, the last to move first.
pub const LISTED: usize = 100;
/// Those that other agents find: the sub-agents too, but no salon of a council, which runs no agent.
pub const LIVING: &str = "NOT archived AND data ->> 'councilId' IS NULL";
const FOUND: usize = 20;
const EXCERPTS: usize = 3;
const EXCERPT: usize = 160;
const WORDS: usize = 8;

/// Those of this machine that a conversation may write to: the last of its own project, then those of the others that
/// are among the last of all.
pub fn reachable(db: &Db, id: ThreadId) -> Result<Vec<Contact>> {
    let (own, config, reach) = (db.get::<Thread>(id)?, super::config(db, id)?, reach(db, id)?);
    if own.archived || config.mode == Mode::Off {
        return Ok(vec![]);
    }
    let (mut near, mut others, mut seen) = (vec![], vec![], 0);
    for other in db.rows::<Thread>(&format!("WHERE {LIVING} AND id <> ?1 ORDER BY updated DESC"), [id])? {
        let theirs = super::config(db, other.id)?;
        let is_near = are_near(&own, &other);
        if theirs.mode == Mode::Off || (!is_near && too_far(&config, &theirs, reach).is_some()) {
            continue;
        }
        seen += usize::from(theirs.remote);
        if is_near && near.len() < LISTED {
            near.push(contact(db, &other, theirs)?);
        } else if !is_near && seen <= LISTED {
            others.push(contact(db, &other, theirs)?);
        }
        if near.len() == LISTED && seen >= LISTED {
            break;
        }
    }
    near.append(&mut others);
    Ok(near)
}

pub fn contact(db: &Db, thread: &Thread, config: Config) -> Result<Contact> {
    let project = projects::of(db, thread)?;
    Ok(Contact {
        core_id: HERE.into(),
        thread_id: thread.id.into(),
        title: thread.title.clone(),
        machine: "Boite".into(),
        resources: config.resources,
        status: thread.status,
        mode: config.mode,
        project_archived: project.as_ref().is_some_and(|project| project.archived == Some(true)),
        project: project.map(|project| project.name),
        agent: agent(thread),
        branch: thread.branch.clone(),
        active_at: Some(thread.updated_at),
        last_completed_at: last_completed(db, thread.id)?,
        shared_thread: None,
        paused: config.paused,
    })
}

pub fn last_completed(db: &Db, thread: ThreadId) -> Result<Option<Time>> {
    let last = "SELECT max(data ->> 'finishedAt') FROM turns WHERE thread = ?1 AND status = 'done'";
    Ok(db.one::<Option<Time>>(last, [thread])?.flatten())
}

/// What is put away of its own project, and of the others where it reaches those.
fn may_reopen(db: &Db, own: &Thread, target: &Thread) -> Result<bool> {
    // Those of a team are its parent's, on this machine or another.
    if team::is_child(db, own)? || team::is_child(db, target)? {
        return Ok(false);
    }
    let (config, theirs) = (super::config(db, own.id)?, super::config(db, target.id)?);
    let kept = target.archived && !target.incognito && own.id != target.id;
    let open = !own.archived && config.mode != Mode::Off && theirs.mode != Mode::Off;
    Ok(kept && open && (are_near(own, target) || too_far(&config, &theirs, reach(db, own.id)?).is_none()))
}

pub fn archived(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Vec<Archived>> {
    let own = view.get::<Thread>(thread_id)?;
    let mut found = vec![];
    for thread in view.rows::<Thread>("WHERE archived AND parent IS NULL ORDER BY updated DESC", [])? {
        if !may_reopen(view, &own, &thread)? {
            continue;
        }
        let project = projects::of(view, &thread)?;
        found.push(Archived {
            id: thread.id,
            title: thread.title,
            project: project.map(|project| project.name),
            status: thread.status,
            branch: thread.branch,
            archived: true,
            done: thread.done_at.map(|_| true),
        });
    }
    Ok(found)
}

pub fn unarchive(tx: &mut Tx, UnarchiveParams { thread_id, target }: UnarchiveParams) -> Result<Named> {
    let own = tx.get::<Thread>(thread_id)?;
    match tx.find::<Thread>(target)? {
        Some(thread) if may_reopen(tx, &own, &thread)? => {
            threads::archive(tx, ArchiveParams { thread_id: target, archived: Some(false), only_if_idle: false })?;
            Ok(Named { id: target })
        }
        _ => refuse!(
            { "field": "target" },
            "target: expected a reachable local Done or archived thread from boite threads --archived"
        ),
    }
}

/// What a search looks for.
pub fn words(query: &str) -> Result<Vec<String>> {
    if query.trim().is_empty() || query.chars().count() > 500 {
        refuse!("query: expected 1 to 500 characters");
    }
    let mut words = vec![];
    for word in query.to_lowercase().split_whitespace().filter(|word| word.chars().count() >= 2) {
        if !words.iter().any(|known| known == word) {
            words.push(word.to_string());
        }
    }
    if words.is_empty() {
        refuse!("query: expected at least one word of two characters or more");
    }
    words.truncate(WORDS);
    Ok(words)
}

/// What a search reads of what was said.
pub enum Chat {
    Open,
    /// Another person sees it, but for the texts that this changes: nobody hears that something was said in those.
    Veiled(fn(String) -> String),
    Closed,
}

pub fn find(db: &Db, among: Vec<Contact>, words: &[String], chat: &Chat) -> Result<Vec<Match>> {
    let mut said = HashMap::new();
    let found = among.into_iter().map(|contact| matched(db, contact, words, chat, &mut said));
    found.filter_map(Result::transpose).collect()
}

pub fn best(mut matches: Vec<Match>) -> Vec<Match> {
    // What a conversation is called says more than what was said in it once.
    let named = |found: &Match| found.matched.iter().filter(|field| *field != "chat").count();
    matches.sort_by_key(|found| Reverse((named(found), found.contact.active_at)));
    matches.truncate(FOUND);
    matches
}

/// A conversation that has every word, in one of its fields or in what was said. `said` keeps where each word was said.
fn matched(
    db: &Db,
    contact: Contact,
    words: &[String],
    chat: &Chat,
    said: &mut HashMap<String, HashMap<ThreadId, Vec<i64>>>,
) -> Result<Option<Match>> {
    let fields = [
        ("title", Some(&contact.title)),
        ("project", contact.project.as_ref()),
        ("branch", contact.branch.as_ref()),
        ("agent", Some(&contact.agent)),
        ("resources", Some(&contact.resources)),
    ];
    let has = |value: Option<&String>, word: &String| value.is_some_and(|value| value.to_lowercase().contains(word));
    let mut matched: Vec<String> = fields
        .iter()
        .filter(|(_, value)| words.iter().any(|word| has(*value, word)))
        .map(|(name, _)| (*name).to_string())
        .collect();
    let mut found = vec![];
    for word in words {
        if !said.contains_key(word) {
            let places = if matches!(chat, Chat::Closed) { HashMap::new() } else { search::said(db, word)? };
            said.insert(word.clone(), places);
        }
        let places = contact.thread_id.thread().and_then(|thread| said[word].get(&thread));
        let its = places.map_or(Ok(vec![]), |places| excerpts(db, places, word, chat))?;
        if its.is_empty() && !fields.iter().any(|(_, value)| has(*value, word)) {
            return Ok(None);
        }
        found.extend(its.into_iter().enumerate());
    }
    // The last text with each of the words, then the ones before.
    found.sort_by_key(|(turn, _)| *turn);
    let mut once = HashSet::new();
    found.retain(|(_, (place, _))| once.insert(*place));
    let excerpts: Vec<_> = found.into_iter().map(|(_, (_, text))| text).take(EXCERPTS).collect();
    if !excerpts.is_empty() {
        matched.push("chat".into());
    }
    Ok(Some(Match { contact, matched, excerpts }))
}

/// What is around a word in the last texts that have it, but for those that whoever looks may not read.
fn excerpts(db: &Db, places: &[i64], word: &str, chat: &Chat) -> Result<Vec<(i64, String)>> {
    let mut found = vec![];
    for place in places {
        let Part::Text(Text { text, .. }) = messages::read(db, "seq = ?1", [place])? else { continue };
        if !matches!(chat, Chat::Veiled(veil) if veil(text.clone()) != text) {
            found.push((*place, around(&text, word)));
        }
        if found.len() == EXCERPTS {
            break;
        }
    }
    Ok(found)
}

/// The words of a text around one of them.
fn around(text: &str, word: &str) -> String {
    let line = words::line(text);
    let at =
        line.to_lowercase().find(word).map_or(0, |at| line.char_indices().filter(|(index, _)| *index < at).count());
    let start = at.saturating_sub(EXCERPT / 2);
    let shown = line.chars().skip(start).take(EXCERPT).collect::<String>();
    let (before, after) =
        (if start > 0 { "..." } else { "" }, if line.chars().count() > start + EXCERPT { "..." } else { "" });
    format!("{before}{}{after}", shown.trim())
}

/// A conversation that an agent may read: any that it finds, done or not.
pub fn readable(db: &Db, own: ThreadId, target: ThreadId) -> Result<Contact> {
    let Some(thread) = db.find::<Thread>(target)? else { refuse!("target: no reachable thread has this address") };
    if own != target {
        let away = Thread { archived: false, ..thread.clone() };
        let reader = db.get::<Thread>(own)?;
        if reader.archived {
            refuse!("an archived thread reads no other");
        }
        match hidden(db, own, &away)? {
            None => {}
            // What a setting closes, its owner opens.
            Some(why) if why == OUT_OF_REACH && reader.project_id != thread.project_id => refuse!("target: {why}"),
            Some(_) => refuse!("target: {target} is not a contact this thread may reach; see boite threads"),
        }
    }
    let config = super::config(db, target)?;
    contact(db, &thread, config)
}
