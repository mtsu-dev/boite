//! The conversations an agent finds: those it may write to, those put away that it may bring back, and those where
//! something was said.

use super::{OUT_OF_REACH, are_near, hidden, letter::agent, reach, too_far};
use crate::{
    error::{Result, refuse},
    messages, order, projects, search,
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
use rusqlite::Params;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

/// How many conversations a list has, the last to move first.
pub const LISTED: usize = 100;
/// Those that other agents find: the sub-agents too, but no salon of a council, which runs no agent.
pub const LIVING: &str = "NOT archived AND data ->> 'councilId' IS NULL";
/// Those that are not [private](Thread::is_private).
pub const PUBLIC: &str = "data ->> 'incognito' IS NOT 1 AND data ->> 'incognitoParent' IS NOT 1";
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
    let near = match own.project_id {
        Some(project) => last(db, false, "id <> ?1 AND project = ?2", (id, project))?,
        None => vec![],
    };
    // The others are open to it, or not one of them is.
    let is_wide = too_far(&config, &Config::default(), reach).is_none();
    let others = if is_wide { last(db, true, "id <> ?1", [id])? } else { vec![] };
    let others = others.into_iter().filter(|other| !are_near(&own, other));
    near.into_iter().chain(others).map(|other| contact(db, &other, super::config(db, other.id)?)).collect()
}

/// The last to move of those that a condition selects and that agents may write to, from other projects too where
/// `is_remote`. The journal chooses them: it may have thousands, and this opens those of the list alone.
pub fn last(db: &Db, is_remote: bool, condition: &str, params: impl Params) -> Result<Vec<Thread>> {
    let closed = if is_remote { "OR NOT data ->> '$.config.remote'" } else { "" };
    let filter = format!(
        "WHERE {condition} AND {LIVING} AND NOT EXISTS (SELECT 1 FROM documents
           WHERE id = 'talk/' || threads.id AND (data ->> '$.config.mode' = 'off' {closed}))
         ORDER BY updated DESC LIMIT {LISTED}"
    );
    db.rows(&filter, params)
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

/// The turns of a conversation come one after the other, so the last to end is among the last that were asked for.
pub fn last_completed(db: &Db, thread: ThreadId) -> Result<Option<Time>> {
    let last = "SELECT max(finished) FROM
                (SELECT finished FROM turns WHERE thread = ?1 AND status = 'done' ORDER BY queued DESC LIMIT 8)";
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
    order::by_key(&mut matches, |found| Reverse((named(found), found.contact.active_at)));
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
    order::by_key(&mut found, |(turn, _)| *turn);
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

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, CouncilId, ProjectId};
    use serde_json::{Value, json};

    fn put(db: &Db, table: &str, id: &str, row: &Value) {
        db.all(&format!("INSERT INTO {table} (id, data) VALUES (?1, ?2)"), (id, row.to_string()), |_| Ok(())).unwrap();
    }

    fn thread(db: &Db, project: Option<ProjectId>, updated: i64, more: &Value) -> ThreadId {
        let id = ThreadId::new();
        let mut row = json!({ "id": id, "projectId": project, "title": "Words of a person", "titleSource": "prompt",
            "providerId": "claude", "accountId": AccountId::new(), "model": null, "effort": null, "sessionId": null,
            "permissionMode": "default", "cwd": "/home/somebody/projects/something", "branch": null, "status": "idle",
            "unread": false, "archived": false, "pinned": false, "createdAt": 1, "updatedAt": updated });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        put(db, "threads", id.as_str(), &row);
        id
    }

    fn allow(db: &Db, thread: ThreadId, mode: &str, remote: bool) {
        let config = json!({ "config": { "mode": mode, "resources": "", "remote": remote, "paused": false } });
        put(db, "documents", &format!("talk/{thread}"), &config);
    }

    fn ids(found: Vec<Contact>) -> Vec<ThreadId> {
        found.into_iter().map(|contact| contact.thread_id.thread().unwrap()).collect()
    }

    /// A row that is no conversation stands behind the hundred of each list: whoever opens it fails.
    #[test]
    fn only_the_conversations_of_the_list_are_opened() {
        let (db, here, there) = (Db::empty(), ProjectId::new(), ProjectId::new());
        let own = thread(&db, Some(here), 9_000, &json!({}));
        let more = [json!({ "archived": true }), json!({ "councilId": CouncilId::new() })];
        for (at, more) in (8_000..).zip(&more) {
            thread(&db, Some(here), at, more);
            thread(&db, Some(there), at, more);
        }
        for project in [here, there] {
            allow(&db, thread(&db, Some(project), 7_000, &json!({})), "off", true);
        }
        let (shut, far_shut) =
            (thread(&db, Some(here), 6_001, &json!({})), thread(&db, Some(there), 6_000, &json!({})));
        allow(&db, shut, "team", false);
        allow(&db, far_shut, "team", false);
        let secret = thread(&db, Some(there), 5_000, &json!({ "incognito": true }));
        let under = thread(&db, Some(there), 4_999, &json!({ "incognitoParent": true }));
        let mut all = vec![];
        for at in (0..120).rev() {
            let id = thread(&db, Some([here, there][at as usize % 2]), 1_000 + at, &json!({}));
            allow(&db, id, "brief", true);
            all.push(id);
        }
        for project in [here, there] {
            for at in 0..60 {
                thread(&db, Some(project), 500 + at, &json!({}));
            }
            put(&db, "threads", project.as_str(), &json!({ "projectId": project, "archived": false, "updatedAt": 1 }));
        }

        let near = ids(reachable(&db, own).unwrap());
        assert_eq!((near.len(), near[0], near[1]), (LISTED, shut, all[1]), "the setting keeps it in its project");
        put(&db, "documents", "settings", &json!({ "coordinationReach": "machine" }));
        let wide = ids(reachable(&db, own).unwrap());
        assert_eq!(wide[..LISTED], near);
        // Fifty of the last hundred that are open to all are of its own project, and two of the others are private.
        let far: Vec<_> = all[..98].iter().copied().step_by(2).collect();
        assert_eq!(wide[LISTED..], [vec![secret, under], far].concat());

        let public = last(&db, true, PUBLIC, []).unwrap();
        assert_eq!(public.iter().map(|thread| thread.id).collect::<Vec<_>>()[..3], [own, all[0], all[1]]);
        assert_eq!(public.len(), LISTED);
        let shared = last(&db, true, &format!("project = ?1 AND {PUBLIC}"), [there]).unwrap();
        assert_eq!((shared.len(), shared[0].id, shared[59].id), (LISTED, all[0], all[118]));
    }
}
