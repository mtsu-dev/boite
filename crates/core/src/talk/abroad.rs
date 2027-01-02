//! The conversations of the other machines, of the group or linked: who is found there, and what an agent reads of them. The
//! letters that go between are in [`mail`](super::mail).

use super::{config, directory, is_found, name_us, out_of_reach, reach, read};
use crate::{
    App, contacts,
    error::{Error, Result, refuse},
    group::{self, Member, ask, links},
    router::Ctx,
    store::{Db, View},
    team::far,
    words::start,
};
use api::{
    Empty, ThreadId,
    letters::{Address, HERE, Mode},
    settings::Reach,
    talk::{Contact, Directory, DirectoryParams, Match, Matches, NOT_HERE, ReadParams, SearchParams, Transcript},
    threads::Thread,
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
    /// Whether whoever asks knows of those that were put away. A core that does not would write to them.
    #[serde(default)]
    away: bool,
}

/// An address as this core writes it, where it may have been given its own id, or `here` as agents say.
pub fn address(app: &App, given: Address) -> Address {
    if is_here(app, &given.core_id) { Address { core_id: HERE.into(), ..given } } else { given }
}

/// Whether the machine in an address is this one.
fn is_here(app: &App, wanted: &str) -> bool {
    matches!(wanted, "" | "here") || far::goes_by((&group::own_name(), &app.keys.id), wanted)
}

/// Why nothing goes between a conversation of this machine and those of another one, or of a contact, when that is so.
/// What a contact reaches is [narrower](contacts).
pub fn refusal(db: &Db, thread: &Thread, machine: &str) -> Result<Option<&'static str>> {
    let config = config(db, thread.id)?;
    let is_there = !thread.archived && thread.council_id.is_none();
    Ok(if !is_there || thread.is_private() || config.mode == Mode::Off {
        Some("recipient is unavailable or coordination is disabled")
    } else if !config.remote {
        Some("recipient has not enabled cross-machine coordination")
    } else if links::machine(db, machine).is_err() && !contacts::knows(db, machine)? {
        Some(REVOKED)
    } else {
        None
    })
}

/// The same for what goes from here, which the owner of this machine allows or not. Two projects that belong together
/// have their own rule: the setting keeps no conversation of the one from the contact that has the other.
pub fn held(db: &Db, thread: &Thread, machine: &str) -> Result<Option<&'static str>> {
    match reach(db, thread.id)? {
        _ if contacts::belongs(db, thread.id, machine)? => refusal(db, thread, machine),
        Reach::Project => Ok(Some(out_of_reach!("project", "another machine", "group"))),
        Reach::Machine => Ok(Some(out_of_reach!("machine", "another machine", "group"))),
        Reach::Group => refusal(db, thread, machine),
    }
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

/// The machines that a conversation still reaches now that all have answered, and which of the contacts' it may still
/// know of. Refuses for one that may not ask them any more: they took a while.
fn still(db: &View, thread: ThreadId, was_remote: bool) -> Result<(Vec<Member>, impl Fn(&Contact) -> bool + use<>)> {
    let (row, config) = (db.get::<Thread>(thread)?, config(db, thread)?);
    if row.archived || config.mode == Mode::Off {
        refuse!("coordination is disabled for this thread");
    }
    if was_remote && !config.remote {
        refuse!("cross-machine coordination is disabled for this thread");
    }
    Ok((reached(db, thread)?, contacts::still(db, thread)?))
}

/// What each machine gave, of those that may still be asked.
fn left<T>(found: Vec<(Member, T)>, still: &[Member]) -> impl Iterator<Item = (Member, T)> {
    found.into_iter().filter(|(from, _)| still.iter().any(|one| one.card.core_id == from.card.core_id))
}

/// Those that the machine in an address may be, of the ones that the conversation reaches: none of them for this machine,
/// and `None` for a name that no machine has.
fn named(view: &View, thread: ThreadId, wanted: &str) -> Result<Option<Vec<Member>>> {
    let mut found = reached(view, thread)?;
    found.retain(|other| far::is_called(other, wanted));
    Ok((is_here(view.app, wanted) || !found.is_empty()).then_some(found))
}

/// A whole list costs a question to every machine, and one more to each contact behind them. For one address only the
/// machine that it names is asked, and its word is the last unless it answers without the conversation: a contact may go
/// by the same name.
pub async fn directory(Ctx { app, .. }: Ctx, asked: DirectoryParams) -> Result<Directory> {
    let DirectoryParams { thread_id, address } = asked;
    if let Some(address) = address {
        let (machine, id) = address.rsplit_once('/').unwrap_or(("", &address));
        if let Some(machines) = app.read(|view| named(view, thread_id, machine))? {
            let near = list(app, thread_id, Some(machines)).await?;
            if !near.unavailable.is_empty() || near.agents.iter().any(|one| one.thread_id.to_string() == id) {
                return Ok(near);
            }
        }
    }
    list(app, thread_id, None).await
}

/// The conversations that one reaches, here and at every machine, or at `only` some without the contacts behind them.
async fn list(app: &'static App, thread_id: ThreadId, only: Option<Vec<Member>>) -> Result<Directory> {
    let is_whole = only.is_none();
    let (machines, own) = app.read(|view| {
        let own = (view.get::<Thread>(thread_id)?.archived, config(view, thread_id)?);
        Ok((only.map_or_else(|| reached(view, thread_id), Ok)?, own))
    })?;
    if own.0 || own.1.mode == Mode::Off {
        return Ok(Directory { agents: vec![], unavailable: vec![] });
    }
    let asked = everywhere::<ask::Directory>(app, machines, Empty {});
    let others = async { if is_whole { contacts::directory(app, thread_id).await } else { Ok(Default::default()) } };
    let ((found, mut unavailable), others) = tokio::join!(asked, others);
    let others = others?;
    // The others took their time: those here are the ones of now.
    let ((still, may), mut agents) =
        app.read(|view| Ok((still(view, thread_id, own.1.remote)?, directory::reachable(view, thread_id)?)))?;
    agents.extend(left(found, &still).flat_map(|(from, all)| all.into_iter().map(move |one| theirs(&from, one))));
    agents.extend(others.0.into_iter().filter(may));
    unavailable.extend(others.1);
    agents.iter_mut().for_each(|agent| name_us(app, &mut agent.core_id, &mut agent.machine));
    Ok(Directory { agents, unavailable })
}

pub async fn search(Ctx { app, .. }: Ctx, SearchParams { thread_id, query }: SearchParams) -> Result<Matches> {
    let words = directory::words(&query)?;
    let (machines, own) = app.read(|view| {
        let own = (view.get::<Thread>(thread_id)?.archived, config(view, thread_id)?);
        Ok((reached(view, thread_id)?, own))
    })?;
    if own.0 || own.1.mode == Mode::Off {
        return Ok(Matches { matches: vec![], unavailable: vec![] });
    }
    let asked = everywhere::<ask::Search>(app, machines, Words { words: words.clone(), away: true });
    let ((found, mut unavailable), others) = tokio::join!(asked, contacts::search(app, thread_id, &words));
    let others = others?;
    let ((still, may), mut matches) = app.read(|view| {
        let still = still(view, thread_id, own.1.remote)?;
        let (near, reached) = (directory::reachable(view, thread_id)?, directory::reached(view, thread_id)?);
        Ok((still, directory::find_all(view, near, &words, reached, |thread| is_found(view, thread_id, thread))?))
    })?;
    matches.iter_mut().for_each(|Match { contact, .. }| name_us(app, &mut contact.core_id, &mut contact.machine));
    for (from, all) in left(found, &still) {
        matches.extend(all.into_iter().map(|one| Match { contact: theirs(&from, one.contact), ..one }));
    }
    matches.extend(others.0.into_iter().filter(|one| may(&one.contact)));
    unavailable.extend(others.1);
    Ok(Matches { matches: directory::best(matches), unavailable })
}

pub async fn read(Ctx { app, .. }: Ctx, asked: ReadParams) -> Result<Transcript> {
    let ReadParams { thread_id, target, page } = asked;
    let target = address(app, target);
    if target.core_id == HERE {
        let Some(target) = target.thread_id.thread() else { refuse!("{NOT_HERE}") };
        let mut found = app.read(|view| read::read(view, thread_id, target, &page))?;
        name_us(app, &mut found.contact.core_id, &mut found.contact.machine);
        return Ok(found);
    }
    read::check(&page, false)?;
    let allowed = |view: &View| match held(view, &view.get(thread_id)?, &target.core_id)? {
        Some(why) => refuse!("{why}"),
        None => Ok(()),
    };
    app.read(|view| allowed(view))?;
    let asked = read::Query { thread_id: target.thread_id.clone(), page };
    if app.read(|view| contacts::knows(view, &target.core_id))? {
        return contacts::look(app, thread_id, &target.core_id, asked).await;
    }
    let machine = app.read(|view| links::machine(view, &target.core_id))?;
    let found = ask::ask::<ask::Read>(app, &machine, &asked).await.map_err(|error| match error {
        Error::Unavailable(why) => Error::Refused(format!("{} did not answer the read: {why}", machine.card.name)),
        error => error,
    })?;
    app.read(|view| allowed(view))?;
    read::given(theirs(&machine, found.contact.clone()), found, &asked.page)
}

/// The conversations here that the other machines reach.
fn open(db: &Db) -> Result<Vec<Contact>> {
    let shown = directory::last(db, true, directory::PUBLIC, [])?;
    shown.iter().map(|thread| directory::contact(db, thread, config(db, thread.id)?)).collect()
}

pub async fn listed(app: &'static App, _: Member, _: Empty) -> Result<Vec<Contact>> {
    Ok(app.read(|view| open(view))?.into_iter().map(|one| ours(app, one)).collect())
}

pub async fn searched(app: &'static App, from: Member, Words { words, away }: Words) -> Result<Vec<Match>> {
    let words = directory::words(&words.join(" "))?;
    let found = app.read(|view| {
        let machine = &from.card.core_id;
        let may_read = links::may_read(view, app, machine)?;
        if may_read && away {
            let all = directory::Reached { near: None, is_wide: true };
            return directory::find_all(view, open(view)?, &words, all, |thread| {
                Ok(refusal(view, thread, machine)?.is_none())
            });
        }
        let mut found = directory::find(view, open(view)?, &words, &directory::Chat::Open)?;
        found.retain(|one| may_read || !one.matched.iter().any(|field| field == "chat"));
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
        let thread = asked.thread_id.thread().map(|id| directory::anywhere(view, id)).transpose()?.flatten();
        let thread = thread.map(|(thread, away)| (Thread { archived: false, ..thread }, away));
        let (thread, away) = match thread {
            Some((thread, away)) if refusal(view, &thread, &from.card.core_id)?.is_none() => (thread, away),
            _ => refuse!("read.threadId: not a thread open to other machines"),
        };
        let contact = Contact { away, ..directory::contact(view, &thread, config(view, thread.id)?)? };
        let contact = ours(app, contact);
        read::transcript(view, contact, &asked.page, |text| text)
    })
}
