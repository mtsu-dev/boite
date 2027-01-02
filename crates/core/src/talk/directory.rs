//! The conversations an agent finds: those it may write to, those put away that it may bring back, and those where
//! something was said.

use super::{OUT_OF_REACH, are_near, hidden, letter::agent, reach, too_far};
use crate::{
    error::{Result, refuse},
    import::IN_PARTS,
    messages, order, projects, search,
    store::{Db, Tx, View},
    team, threads, words,
};
use api::{
    ProjectId, ThreadId, Time,
    letters::{HERE, Mode},
    messages::{Part, Text},
    settings::Reach,
    talk::{Archived, Away, Config, Contact, Match, NOT_HERE, Named, UnarchiveParams},
    threads::{ArchiveParams, Thread, ThreadParams},
};
use rusqlite::Params;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, hash_map::Entry},
};

/// How many conversations a list has, the last to move first.
pub const LISTED: usize = 100;
/// Those that other agents find: the sub-agents too, but no salon of a council, which runs no agent.
pub const LIVING: &str = "NOT archived AND data ->> 'councilId' IS NULL";
/// Those that are not [private](Thread::is_private).
pub const PUBLIC: &str = "data ->> 'incognito' IS NOT 1 AND data ->> 'incognitoParent' IS NOT 1";
const FOUND: usize = 20;
/// How many of them were put away at least, where there are that many.
const PUT_AWAY: usize = 5;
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
    let others = if is_wide(&config, reach) { last(db, true, "id <> ?1", [id])? } else { vec![] };
    let others = others.into_iter().filter(|other| !are_near(&own, other));
    near.into_iter().chain(others).map(|other| contact(db, &other, super::config(db, other.id)?)).collect()
}

/// Whether the other projects are open to a conversation, or not one of them is.
fn is_wide(config: &Config, reach: Reach) -> bool {
    too_far(config, &Config::default(), reach).is_none()
}

/// Where a conversation looks for what was put away.
pub fn reached(db: &Db, id: ThreadId) -> Result<Reached> {
    let is_wide = is_wide(&super::config(db, id)?, reach(db, id)?);
    Ok(Reached { near: db.get::<Thread>(id)?.project_id, is_wide })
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
        away: put_away(thread),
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
    let all = "INDEXED BY threads_placed WHERE archived AND parent IS NULL ORDER BY updated DESC";
    for thread in view.rows::<Thread>(all, [])? {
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

/// Where each word was said.
type Said = HashMap<String, HashMap<ThreadId, Vec<i64>>>;

pub fn find(db: &Db, among: Vec<Contact>, words: &[String], chat: &Chat) -> Result<Vec<Match>> {
    of_these(db, among, words, chat, &mut HashMap::new())
}

fn of_these(db: &Db, among: Vec<Contact>, words: &[String], chat: &Chat, said: &mut Said) -> Result<Vec<Match>> {
    let found = among.into_iter().map(|contact| matched(db, contact, words, chat, said));
    found.filter_map(Result::transpose).collect()
}

/// Which of those that were put away a search goes through.
pub struct Reached {
    /// The project of whoever looks.
    pub near: Option<ProjectId>,
    /// Whether it looks in the others too.
    pub is_wide: bool,
}

/// Those that were put away, the last to move first, with all that a search goes by but their words. What may not be
/// read is left out here: there can be thousands, and whoever looks opens the ones that it shows. So is one of an older
/// Boite [whose setting is not here](is_unsettled).
fn put_aside(db: &Db, Reached { near, is_wide }: Reached) -> Result<Vec<(ThreadId, String)>> {
    let sql = format!(
        "SELECT away.id, concat_ws(' ', away.data ->> 'title', projects.data ->> 'name', away.data ->> 'branch',
           away.data ->> 'providerId', away.data ->> 'model', talk.data ->> '$.config.resources')
         FROM (SELECT id, data FROM
             (SELECT id, data FROM threads WHERE archived UNION ALL SELECT id, data FROM trash
              UNION ALL SELECT id, data FROM shelved)
           WHERE data ->> 'councilId' IS NULL AND {PUBLIC}) AS away
         LEFT JOIN projects ON projects.id = away.data ->> 'projectId'
         LEFT JOIN documents AS talk ON talk.id = 'talk/' || away.id
         WHERE talk.data ->> '$.config.mode' IS NOT 'off' AND (talk.id IS NOT NULL OR away.id NOT IN
             (SELECT substr(id, 10) FROM documents
              WHERE id >= 'imported:thr_' AND id < 'imported:thr`' AND {IN_PARTS}))
           AND (away.data ->> 'projectId' = ?1 OR ?2 AND talk.data ->> '$.config.remote' IS NOT 0)
         ORDER BY away.data ->> 'updatedAt' DESC"
    );
    db.all(&sql, (near, is_wide), |row| Ok((row.get(0)?, row.get::<_, String>(1)?.to_lowercase())))
}

/// The same with those that were put away, however long ago, of which `may` says whether one that lives would be found.
pub fn find_all(
    db: &Db,
    among: Vec<Contact>,
    words: &[String],
    reached: Reached,
    may: impl Fn(&Thread) -> Result<bool>,
) -> Result<Vec<Match>> {
    let mut said = HashMap::new();
    let mut found = of_these(db, among, words, &Chat::Open, &mut said)?;
    for word in words {
        places(db, word, &Chat::Open, &mut said)?;
    }
    let mut away = put_aside(db, reached)?;
    away.retain(|(id, called)| words.iter().all(|word| is_in(called, word) || said[word].contains_key(id)));
    order::by_key(&mut away, |(_, called)| Reverse(words.iter().filter(|word| is_in(called, word)).count()));
    let most = found.len() + FOUND;
    for (id, _) in away {
        let Some((thread, state)) = anywhere(db, id)? else { continue };
        if !thread.is_private() && may(&Thread { archived: false, ..thread.clone() })? {
            let contact = Contact { away: state, ..contact(db, &thread, super::config(db, id)?)? };
            found.extend(matched(db, contact, words, &Chat::Open, &mut said)?);
        }
        if found.len() == most {
            break;
        }
    }
    Ok(found)
}

/// Those that can answer come first, and leave some room for those that were put away.
pub fn best(mut matches: Vec<Match>) -> Vec<Match> {
    // What a conversation is called says more than what was said in it once.
    let named = |found: &Match| found.matched.iter().filter(|field| *field != "chat").count();
    let is_away = |found: &Match| found.contact.away.is_some();
    order::by_key(&mut matches, |found| (is_away(found), Reverse((named(found), found.contact.active_at))));
    let away = matches.iter().filter(|found| is_away(found)).count();
    let open = matches.len() - away;
    matches.drain(open.min(FOUND - away.min(PUT_AWAY))..open);
    matches.truncate(FOUND);
    matches
}

/// Whether what a conversation is called has a word, which may be [several](search::place) in one.
fn is_in(text: &str, word: &str) -> bool {
    text.to_lowercase().contains(word) || search::place(text, word).is_some()
}

/// A conversation that has every word, in one of its fields or in what was said. `said` keeps where each word was said.
fn matched(db: &Db, contact: Contact, words: &[String], chat: &Chat, said: &mut Said) -> Result<Option<Match>> {
    let fields = [
        ("title", Some(&contact.title)),
        ("project", contact.project.as_ref()),
        ("branch", contact.branch.as_ref()),
        ("agent", Some(&contact.agent)),
        ("resources", Some(&contact.resources)),
    ];
    let has = |value: Option<&String>, word: &String| value.is_some_and(|value| is_in(value, word));
    let mut matched: Vec<String> = fields
        .iter()
        .filter(|(_, value)| words.iter().any(|word| has(*value, word)))
        .map(|(name, _)| (*name).to_string())
        .collect();
    let mut found = vec![];
    for word in words {
        let places = places(db, word, chat, said)?;
        let places = contact.thread_id.thread().and_then(|thread| places.get(&thread));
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

/// Where a word was said, which is looked for once.
fn places<'a>(db: &Db, word: &str, chat: &Chat, said: &'a mut Said) -> Result<&'a HashMap<ThreadId, Vec<i64>>> {
    Ok(match said.entry(word.into()) {
        Entry::Occupied(known) => known.into_mut(),
        Entry::Vacant(new) => {
            new.insert(if matches!(chat, Chat::Closed) { HashMap::new() } else { search::said(db, word)? })
        }
    })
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
    let as_it_is = line.to_lowercase().find(word);
    let as_it_is = as_it_is.map(|at| line.char_indices().filter(|(index, _)| *index < at).count());
    let at = as_it_is.or_else(|| search::place(&line, word)).unwrap_or_default();
    let start = at.saturating_sub(EXCERPT / 2);
    let shown = line.chars().skip(start).take(EXCERPT).collect::<String>();
    let (before, after) =
        (if start > 0 { "..." } else { "" }, if line.chars().count() > start + EXCERPT { "..." } else { "" });
    format!("{before}{}{after}", shown.trim())
}

/// Whether nobody knows here what one that comes from an older Boite allowed: that comes with the rest of it.
fn is_unsettled(db: &Db, id: ThreadId) -> Result<bool> {
    let sql = format!(
        "SELECT 1 FROM documents WHERE id = 'imported:' || ?1 AND {IN_PARTS}
           AND NOT EXISTS (SELECT 1 FROM documents WHERE id = 'talk/' || ?1)"
    );
    Ok(db.one::<i64>(&sql, [id])?.is_some())
}

/// A conversation of this machine wherever it is, and how it was put away. A deleted one is in the trash, or went with
/// its project.
pub fn anywhere(db: &Db, id: ThreadId) -> Result<Option<(Thread, Option<Away>)>> {
    let (thread, away) = match db.find::<Thread>(id)? {
        Some(thread) => {
            let away = put_away(&thread);
            (thread, away)
        }
        None => {
            let sql = "SELECT data FROM trash WHERE id = ?1 UNION ALL SELECT data FROM shelved WHERE id = ?1";
            let Some(row) = db.one::<String>(sql, [id])? else { return Ok(None) };
            (serde_json::from_str::<Thread>(&row)?, Some(Away::Deleted))
        }
    };
    let is_shut = away == Some(Away::Deleted) && thread.is_private() || away.is_some() && is_unsettled(db, id)?;
    Ok((!is_shut).then_some((thread, away)))
}

fn put_away(thread: &Thread) -> Option<Away> {
    thread.archived.then_some(if thread.done_at.is_some() { Away::Done } else { Away::Archived })
}

/// A conversation that an agent may read: any that it finds, also one that was put away.
pub fn readable(db: &Db, own: ThreadId, target: ThreadId) -> Result<Contact> {
    // A private one that ended is read by whoever gave it its work, and no search has its address.
    let is_shut =
        |thread: &Thread| thread.is_private() && ![Some(thread.id), thread.parent_thread_id].contains(&Some(own));
    let found = anywhere(db, target)?.filter(|(thread, away)| away.is_none() || !is_shut(thread));
    let Some((thread, state)) = found else { refuse!("{NOT_HERE}") };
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
    Ok(Contact { away: state, ..contact(db, &thread, config)? })
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, CouncilId};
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

    fn found(db: &Db, own: ThreadId, query: &str) -> Vec<Match> {
        let (words, reached) = (words(query).unwrap(), reached(db, own).unwrap());
        let may = |thread: &Thread| {
            assert!(super::super::is_found(db, own, thread).unwrap(), "{} was to be left out before", thread.title);
            Ok(true)
        };
        best(find_all(db, reachable(db, own).unwrap(), &words, reached, may).unwrap())
    }

    /// Whoever looks opens only what it shows: what it may not read never stands in the way of what it may.
    #[test]
    fn what_was_put_away_is_found_as_far_as_the_one_who_looks_reaches() {
        let (db, here, there) = (Db::empty(), ProjectId::new(), ProjectId::new());
        let own = thread(&db, Some(here), 9_000, &json!({}));
        let away = |project, updated, more: Value| {
            let mut row = json!({ "archived": true, "title": "The barn door" });
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            thread(&db, Some(project), updated, &row)
        };
        let (near, far) = (away(here, 100, json!({})), away(there, 101, json!({})));
        for (at, more) in (200..).zip([
            json!({ "councilId": CouncilId::new() }),
            json!({ "incognito": true }),
            json!({ "incognitoParent": true }),
        ]) {
            away(here, at, more);
        }
        allow(&db, away(here, 300, json!({})), "off", true);
        allow(&db, away(there, 301, json!({})), "off", true);
        let kept = away(there, 302, json!({}));
        allow(&db, kept, "brief", false);
        let named = away(here, 50, json!({ "title": "Something else" }));
        let resources =
            json!({ "config": { "mode": "brief", "resources": "the barn", "remote": false, "paused": false } });
        put(&db, "documents", &format!("talk/{named}"), &resources);
        // What an older Boite had allowed in these is still there.
        let unsettled = [0, 1, 2].map(|mark| {
            let id = away(here, 400 + mark, json!({}));
            put(&db, "documents", &format!("imported:{id}"), &json!(mark));
            id
        });
        put(&db, "documents", &format!("imported:{near}"), &json!(2));
        allow(&db, near, "brief", true);
        let those = |query| {
            found(&db, own, query).into_iter().map(|one| one.contact.thread_id.thread().unwrap()).collect::<Vec<_>>()
        };

        assert_eq!(those("barn"), [near, named], "the setting keeps it in its project");
        assert!(unsettled.iter().all(|id| readable(&db, own, *id).is_err()) && readable(&db, own, near).is_ok());
        put(&db, "documents", "settings", &json!({ "coordinationReach": "machine" }));
        assert_eq!(those("barn door"), [far, near]);
        assert_eq!(those("barn"), [far, near, named]);
    }

    #[test]
    fn a_private_one_that_ended_is_read_by_whoever_gave_it_its_work() {
        let (db, here) = (Db::empty(), ProjectId::new());
        let [own, other] = [(); 2].map(|()| thread(&db, Some(here), 9_000, &json!({ "incognito": true })));
        let more = json!({ "archived": true, "incognitoParent": true, "parentThreadId": own });
        let child = thread(&db, Some(here), 100, &more);
        assert!(readable(&db, own, child).is_ok() && readable(&db, other, child).is_err());
    }

    #[test]
    fn those_that_can_answer_come_first_and_leave_room_for_the_others() {
        let (db, here) = (Db::empty(), ProjectId::new());
        let own = thread(&db, Some(here), 1, &json!({ "title": "Mine" }));
        let of = |open: usize, away: usize| {
            for (count, archived) in [(open, false), (away, true)] {
                for at in 0..count {
                    // Those put away moved later and have the word in two places.
                    let more =
                        json!({ "title": "The barn", "archived": archived, "branch": archived.then_some("barn") });
                    thread(&db, Some(here), 100 + i64::try_from(at).unwrap() + 1_000 * i64::from(archived), &more);
                }
            }
            let is_away = found(&db, own, "barn").iter().map(|one| one.contact.away.is_some()).collect::<Vec<_>>();
            assert!(is_away.is_sorted(), "{is_away:?}");
            (is_away.iter().filter(|is| !**is).count(), is_away.iter().filter(|is| **is).count())
        };
        assert_eq!(of(3, 2), (3, 2));
        assert_eq!(of(0, 28), (3, 17));
        assert_eq!(of(27, 0), (15, 5));
    }
}
