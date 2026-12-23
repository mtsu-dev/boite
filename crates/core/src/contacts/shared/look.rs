//! The conversations of the two projects, for whoever may look at one of them: which there are, which have some words,
//! and what was said in one, if its owner lets others read it.

use super::{Asking, Kept, actor, get, queue::ask};
use crate::{
    App,
    contacts::{Known, face, reach, remote},
    error::{Error, Result, refuse},
    group,
    router::Ctx,
    store::Db,
    talk::{self, directory, read},
    words::start,
};
use api::{
    letters::Mode,
    shared::{Listed, Matches, Place, ReadAsked, ReadParams, Scope, SearchParams, SharedThread, ThreadRef},
    talk::{Contact, Match, Transcript},
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How the other side says that a conversation is none of this association. Another may have it.
pub const NOT_SHARED: &str = "expected an available thread of this shared project";

#[derive(Serialize, Deserialize)]
pub struct Words {
    pub query: String,
}

/// A conversation here, as whoever asks sees it, by the id it has here. None for one that takes no part.
fn entry(db: &Db, asking: &Asking, thread: &Thread) -> Result<Option<SharedThread>> {
    let kept = &asking.kept;
    let config = talk::config(db, thread.id)?;
    let is_of = thread.project_id.is_some_and(|id| id.to_string() == kept.project);
    if !is_of || config.mode == Mode::Off || !config.remote || thread.is_private() || thread.parent_thread_id.is_some()
    {
        return Ok(None);
    }
    let place = ThreadRef::new(kept.local().clone(), thread.id.into());
    let contact = remote::veil(directory::contact(db, thread, config)?);
    let machine = face(db)?.unwrap_or_else(group::own_name);
    let agent = Contact {
        machine: machine.clone(),
        title: start(&contact.title, 200),
        shared_thread: Some(place.clone()),
        ..contact
    };
    let is_own = asking.who.project() == kept.local();
    let read_threads = is_own || kept.known(db)?.is_some_and(|known| reach::may_read(&known, thread));
    Ok(Some(SharedThread { place, agent, machine, read_threads }))
}

/// One of those, by what letters reach it at: the machine that is linked to the contact answers for it.
fn addressed(agent: Contact) -> Contact {
    let Some(place) = &agent.shared_thread else { return agent };
    let address = place.address.clone();
    Contact { core_id: address.core_id, thread_id: address.thread_id, ..agent }
}

/// The conversations here, the last to move first.
pub fn listed(db: &Db, asking: &Asking) -> Result<Vec<SharedThread>> {
    let outward = |one: SharedThread| SharedThread { agent: addressed(one.agent), ..one };
    Ok(entries(db, asking)?.into_iter().map(outward).collect())
}

fn entries(db: &Db, asking: &Asking) -> Result<Vec<SharedThread>> {
    let mut found = vec![];
    let sql = "WHERE NOT archived AND parent IS NULL AND project = ?1 ORDER BY updated DESC";
    for thread in db.rows::<Thread>(sql, [&asking.kept.project])? {
        found.extend(entry(db, asking, &thread)?);
        if found.len() == directory::LISTED {
            break;
        }
    }
    Ok(found)
}

pub fn searched(db: &Db, asking: &Asking, query: &str) -> Result<Vec<Match>> {
    let words = directory::words(query)?;
    let (open, closed): (Vec<_>, Vec<_>) = entries(db, asking)?.into_iter().partition(|one| one.read_threads);
    let agents = |all: Vec<SharedThread>| all.into_iter().map(|one| one.agent).collect::<Vec<_>>();
    let mut found = directory::find(db, agents(open), &words, &directory::Chat::Veiled(remote::veiled))?;
    found.extend(directory::find(db, agents(closed), &words, &directory::Chat::Closed)?);
    let outward = |one: Match| Match { contact: addressed(one.contact), ..one };
    Ok(directory::best(found).into_iter().map(outward).collect())
}

pub fn shown(db: &Db, asking: &Asking, ReadAsked { target, page }: &ReadAsked) -> Result<Transcript> {
    read::check(page, false)?;
    if target.project != *asking.kept.local() {
        refuse!("target.project: expected the associated destination endpoint");
    }
    let thread = target.thread_id.thread().map(|id| db.find::<Thread>(id)).transpose()?.flatten();
    let entry = thread.map(|thread| entry(db, asking, &thread)).transpose()?.flatten();
    let Some(entry) = entry else { refuse!("target.threadId: {NOT_SHARED}") };
    if !entry.read_threads {
        refuse!("target.threadId: destination project requires readThreads");
    }
    let found = read::transcript(db, entry.agent, page, remote::veiled)?;
    Ok(Transcript { contact: addressed(found.contact), ..found })
}

/// Whoever asks, with the contact that has the other project.
fn open(app: &'static App, is_agent: bool, scope: &Scope) -> Result<(Asking, Known)> {
    app.read(|view| {
        let asking = Asking::open(view, is_agent, scope)?;
        let known = super::known(view, &asking.kept)?;
        Ok((asking, known))
    })
}

/// It may still ask, of the same consent, now that the other side answered.
fn still(db: &Db, is_agent: bool, scope: &Scope, before: &Kept) -> Result<()> {
    before.check_same(db)?;
    actor(db, is_agent, scope.thread_id, &get(db, &scope.shared_project_id)?).map(drop)
}

/// One of theirs as this owner sees it, if it is of the project that was asked.
fn theirs(kept: &Kept, known: &Known, agent: Contact) -> Result<Contact> {
    let place = agent.shared_thread.clone();
    let is_it = |place: &ThreadRef| ThreadRef::called(kept.remote().clone(), &agent.thread_id).as_ref() == Some(place);
    let Some(place) = place.filter(is_it) else {
        refuse!("threads.ref.project: expected the exact associated endpoint");
    };
    Ok(Contact { shared_thread: Some(place), ..remote::theirs(&known.core_id, &known.name, agent)? })
}

/// What the other side has, or that it is away.
fn or_away<T>(kept: &Kept, answer: Result<Vec<T>>) -> Result<(Vec<T>, Vec<Place>)> {
    match answer {
        Ok(found) => Ok((found, vec![])),
        Err(Error::Unavailable(_)) => Ok((vec![], vec![kept.remote().clone()])),
        Err(error) => Err(error),
    }
}

pub async fn threads(Ctx { app, caller, .. }: Ctx, scope: Scope) -> Result<Listed> {
    all_threads(app, caller.is_agent(), &scope).await
}

pub async fn all_threads(app: &'static App, is_agent: bool, scope: &Scope) -> Result<Listed> {
    let (asking, known) = open(app, is_agent, scope)?;
    let kept = &asking.kept;
    let answer = ask::<Vec<SharedThread>>(app, &asking, "threads", &json!({})).await;
    let answer = answer.and_then(|found| {
        let one = |one: SharedThread| {
            let agent = Contact { shared_thread: Some(one.place.clone()), ..one.agent };
            Ok(SharedThread { agent: theirs(kept, &known, agent)?, ..one })
        };
        found.into_iter().take(directory::LISTED).map(one).collect()
    });
    let (found, unavailable) = or_away(kept, answer)?;
    let mut threads = app.read(|view| {
        still(view, is_agent, scope, kept)?;
        listed(view, &asking)
    })?;
    threads.extend(found);
    Ok(Listed { threads, unavailable })
}

pub async fn search(Ctx { app, caller, .. }: Ctx, SearchParams { scope, query }: SearchParams) -> Result<Matches> {
    all_matches(app, caller.is_agent(), &scope, query).await
}

pub async fn all_matches(app: &'static App, is_agent: bool, scope: &Scope, query: String) -> Result<Matches> {
    let (asking, known) = open(app, is_agent, scope)?;
    directory::words(&query)?;
    let words = Words { query };
    let answer = ask::<Vec<Match>>(app, &asking, "search", &words).await.and_then(|found| {
        let one = |one: Match| {
            remote::check_match(&one)?;
            Ok(Match { contact: theirs(&asking.kept, &known, one.contact)?, ..one })
        };
        found.into_iter().take(directory::LISTED).map(one).collect()
    });
    let (found, unavailable) = or_away(&asking.kept, answer)?;
    let mut matches = app.read(|view| {
        still(view, is_agent, scope, &asking.kept)?;
        searched(view, &asking, &words.query)
    })?;
    matches.extend(found);
    Ok(Matches { matches, unavailable })
}

pub async fn read(Ctx { app, caller, .. }: Ctx, ReadParams { scope, asked }: ReadParams) -> Result<Transcript> {
    one_thread(app, caller.is_agent(), &scope, asked).await
}

pub async fn one_thread(app: &'static App, is_agent: bool, scope: &Scope, asked: ReadAsked) -> Result<Transcript> {
    let (asking, known) = open(app, is_agent, scope)?;
    let kept = &asking.kept;
    if asked.target != ThreadRef::new(asked.target.project.clone(), asked.target.thread_id.clone()) {
        refuse!("target.address: expected the selected endpoint public thread address");
    }
    if asked.target.project == *kept.local() {
        return app.read(|view| shown(view, &asking, &asked));
    }
    if asked.target.project != *kept.remote() {
        refuse!("target.project: expected one of the two associated endpoints");
    }
    read::check(&asked.page, false)?;
    let found = ask::<Transcript>(app, &asking, "read", &asked).await?;
    // It may have been read before the owner there closed it, and have come only now.
    ask::<Value>(app, &asking, "view", &json!({})).await?;
    app.read(|view| still(view, is_agent, scope, kept))?;
    if found.contact.thread_id != asked.target.address.thread_id {
        refuse!("transcript.contact: expected the requested thread");
    }
    let contact = Contact { shared_thread: Some(asked.target), ..found.contact };
    Ok(Transcript { contact: theirs(kept, &known, contact)?, ..found })
}
