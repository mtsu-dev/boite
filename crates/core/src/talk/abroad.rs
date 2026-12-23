//! The conversations of the other machines, of the group or linked: who is found there, and what an agent reads of them. The
//! letters that go between are in [`mail`](super::mail).

use super::{config, directory, name_us, reach, read};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{self, Member, ask, links},
    router::Ctx,
    store::{Db, View},
    words::start,
};
use api::{
    Empty, ThreadId,
    letters::{Address, HERE, Mode},
    settings::Reach,
    talk::{Contact, Directory, Match, Matches, ReadParams, SearchParams, Transcript},
    threads::{Thread, ThreadParams},
};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::timeout;

/// How long an agent waits for the machines that do not answer.
const PATIENCE: Duration = Duration::from_secs(5);
pub const REVOKED: &str = "Machine permission revoked";
/// The longest title that another machine takes.
pub const TITLE: usize = 200;

#[derive(Serialize, Deserialize)]
pub struct Words {
    words: Vec<String>,
}

/// An address as this core writes it, where it may have been given its own name.
pub fn address(app: &App, given: Address) -> Address {
    if given.core_id == app.keys.id { Address { core_id: HERE.into(), ..given } } else { given }
}

/// Why nothing goes between a conversation of this machine and those of another one, when that is so.
pub fn refusal(db: &Db, thread: &Thread, machine: &str) -> Result<Option<&'static str>> {
    let config = config(db, thread.id)?;
    Ok(if thread.archived || thread.is_private() || config.mode == Mode::Off {
        Some("recipient is unavailable or coordination is disabled")
    } else if !config.remote {
        Some("recipient has not enabled cross-machine coordination")
    } else if links::machine(db, machine).is_err() {
        Some(REVOKED)
    } else {
        None
    })
}

/// The same for what goes from here, which the owner of this machine allows or not.
pub fn held(db: &Db, thread: &Thread, machine: &str) -> Result<Option<&'static str>> {
    if reach(db)? != Reach::Group {
        return Ok(Some(
            "the setting coordinationReach keeps the threads of this machine from those of the others; ask the owner \
             to open it with: boite settings request coordinationReach group --why \"<reason>\"",
        ));
    }
    refusal(db, thread, machine)
}

/// The machines that a conversation reaches.
fn reached(db: &View, thread: ThreadId) -> Result<Vec<Member>> {
    let thread = db.get::<Thread>(thread)?;
    let mut open = vec![];
    for other in links::machines(db, db.app)? {
        if held(db, &thread, &other.card.core_id)?.is_none() {
            open.push(other);
        }
    }
    Ok(open)
}

/// Asks several machines the same, and gives the names of those that did not answer.
async fn everywhere<O: ask::Operation>(
    app: &'static App,
    machines: Vec<Member>,
    body: O::Body,
) -> (Vec<(Member, O::Answer)>, Vec<String>) {
    let body = &body;
    let asked = machines.into_iter().map(|machine| async move {
        let answer = timeout(PATIENCE, ask::ask::<O>(app, &machine, body)).await;
        (machine, answer.ok().and_then(Result::ok))
    });
    let (mut found, mut unavailable) = (vec![], vec![]);
    for (machine, answer) in join_all(asked).await {
        match answer {
            Some(answer) => found.push((machine, answer)),
            None => unavailable.push(machine.card.name),
        }
    }
    (found, unavailable)
}

/// One of theirs, under the name this machine knows them by.
fn theirs(machine: &Member, contact: Contact) -> Contact {
    Contact { core_id: machine.card.core_id.clone(), machine: machine.card.name.clone(), ..contact }
}

/// One of ours, as the other machines see it.
pub fn ours(app: &App, contact: Contact) -> Contact {
    let title = start(&contact.title, TITLE);
    Contact { core_id: app.keys.id.clone(), machine: group::own_name(), title, ..contact }
}

pub async fn directory(Ctx { app, caller, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Directory> {
    let (mut agents, machines) =
        app.read(|view| Ok((directory::reachable(view, thread_id)?, reached(view, thread_id)?)))?;
    let (found, unavailable) = everywhere::<ask::Directory>(app, machines, Empty {}).await;
    agents.extend(found.into_iter().flat_map(|(from, all)| all.into_iter().map(move |one| theirs(&from, one))));
    name_us(app, caller, agents.iter_mut().map(|agent| &mut agent.core_id));
    Ok(Directory { agents, unavailable })
}

pub async fn search(Ctx { app, .. }: Ctx, SearchParams { thread_id, query }: SearchParams) -> Result<Matches> {
    let words = directory::words(&query)?;
    let (mut matches, machines) = app.read(|view| {
        let reachable = directory::reachable(view, thread_id)?;
        Ok((directory::find(view, reachable, &words)?, reached(view, thread_id)?))
    })?;
    let (found, unavailable) = everywhere::<ask::Search>(app, machines, Words { words }).await;
    for (from, all) in found {
        matches.extend(all.into_iter().map(|one| Match { contact: theirs(&from, one.contact), ..one }));
    }
    Ok(Matches { matches: directory::best(matches), unavailable })
}

pub async fn read(Ctx { app, .. }: Ctx, asked: ReadParams) -> Result<Transcript> {
    let ReadParams { thread_id, target, page } = asked;
    let target = address(app, target);
    if target.core_id == HERE {
        return app.read(|view| read::read(view, thread_id, target.thread_id, &page));
    }
    read::check(&page, false)?;
    let machine = app.read(|view| {
        if let Some(why) = held(view, &view.get(thread_id)?, &target.core_id)? {
            refuse!("{why}");
        }
        links::machine(view, &target.core_id)
    })?;
    let asked = read::Query { thread_id: target.thread_id, page };
    let found = ask::ask::<ask::Read>(app, &machine, &asked).await.map_err(|error| match error {
        Error::Unavailable(why) => Error::Refused(format!("{} did not answer the read: {why}", machine.card.name)),
        error => error,
    })?;
    Ok(Transcript { contact: theirs(&machine, found.contact), ..found })
}

/// The conversations here that the other machines reach.
fn open(db: &Db) -> Result<Vec<Contact>> {
    let mut found = vec![];
    for thread in db.rows::<Thread>("WHERE NOT archived AND parent IS NULL ORDER BY updated DESC", [])? {
        let config = config(db, thread.id)?;
        if config.mode != Mode::Off && config.remote && !thread.is_private() {
            found.push(directory::contact(db, &thread, config)?);
            if found.len() == directory::LISTED {
                break;
            }
        }
    }
    Ok(found)
}

pub async fn listed(app: &'static App, _: Member, _: Empty) -> Result<Vec<Contact>> {
    Ok(app.read(|view| open(view))?.into_iter().map(|one| ours(app, one)).collect())
}

pub async fn searched(app: &'static App, from: Member, Words { words }: Words) -> Result<Vec<Match>> {
    let words = directory::words(&words.join(" "))?;
    let found = app.read(|view| {
        let mut found = directory::find(view, open(view)?, &words)?;
        if !links::may_read(view, app, &from.card.core_id)? {
            found.retain(|one| !one.matched.iter().any(|field| field == "chat"));
        }
        Ok(found)
    })?;
    Ok(directory::best(found).into_iter().map(|one| Match { contact: ours(app, one.contact), ..one }).collect())
}

pub async fn shown(app: &'static App, from: Member, asked: read::Query) -> Result<Transcript> {
    read::check(&asked.page, false)?;
    app.read(|view| {
        if !links::may_read(view, app, &from.card.core_id)? {
            refuse!(
                "agents on this machine are not allowed to read conversations; enable their access in Machines on the \
                 destination"
            );
        }
        let thread = view.find::<Thread>(asked.thread_id)?.map(|thread| Thread { archived: false, ..thread });
        let Some(thread) = thread.filter(|thread| thread.parent_thread_id.is_none()) else {
            refuse!("read.threadId: not a thread open to other machines");
        };
        if let Some(why) = refusal(view, &thread, &from.card.core_id)? {
            refuse!("{why}");
        }
        let contact = ours(app, directory::contact(view, &thread, config(view, thread.id)?)?);
        read::transcript(view, contact, &asked.page)
    })
}
