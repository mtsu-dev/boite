//! The conversations of the other machines of the group: who is found there, and the letters that go between.
//!
//! A letter for one of them is a row like any other, that waits for a machine instead of a reader. The machine gets it
//! on a [visit](group::visit), keeps it as one of its own, and says how it stands whenever it gets it again. That is
//! asked less and less often, until somebody read it or it went stale.

use super::{changed, config, directory, letter::agent, name_us, post, reach, read, send::FRESH};
use crate::{
    App,
    error::{Result, refuse},
    group::{self, Member, ask},
    letters,
    router::Ctx,
    store::{Db, Tx, View},
};
use api::{
    Empty, ThreadId, Time,
    letters::{Address, Correspondent, HERE, Letter, LetterStatus, Mode, Origin},
    projects::Project,
    settings::Reach,
    talk::{Contact, Directory, LONGEST, Match, Matches, Of, ReadParams, SearchParams, Transcript},
    threads::Thread,
};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};
use tokio::time::timeout;

/// How long an agent waits for the machines that do not answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// How soon a machine is asked again how a letter stands, at the least.
const SOON: Duration = Duration::from_secs(2);
const REVOKED: &str = "Machine permission revoked";
const TITLE: usize = 200;

/// How a letter stands at the machine it was for.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    id: String,
    from: Address,
    to: Address,
    to_title: String,
    #[serde(default)]
    to_project: Option<String>,
    status: State,
    error: Option<String>,
}

/// As every version of Boite says it. Of the first three it can still become any of the others.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Queued,
    Received,
    Uncertain,
    Delivered,
    Expired,
    Rejected,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    id: String,
    from_thread_id: ThreadId,
}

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
    } else if group::member(db, machine).is_err() {
        Some(REVOKED)
    } else {
        None
    })
}

/// The same for what goes from here, which the owner of this machine allows or not.
fn held(db: &Db, thread: &Thread, machine: &str) -> Result<Option<&'static str>> {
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
    let mut others = group::others(db, db.app)?;
    let mut failed = Ok(());
    others.retain(|other| {
        held(db, &thread, &other.card.core_id).map(|why| why.is_none()).unwrap_or_else(|error| {
            failed = Err(error);
            false
        })
    });
    failed.map(|()| others)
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
fn ours(app: &App, contact: Contact) -> Contact {
    let title = contact.title.chars().take(TITLE).collect();
    Contact { core_id: app.keys.id.clone(), machine: group::own_name(), title, ..contact }
}

pub async fn directory(Ctx { app, caller, .. }: Ctx, Of { thread_id }: Of) -> Result<Directory> {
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
        group::member(view, &target.core_id)
    })?;
    let found = ask::ask::<ask::Read>(app, &machine, &read::Query { thread_id: target.thread_id, page }).await?;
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
        if !group::may_read(view, app, &from.card.core_id)? {
            found.retain(|one| !one.matched.iter().any(|field| field == "chat"));
        }
        Ok(found)
    })?;
    Ok(directory::best(found).into_iter().map(|one| Match { contact: ours(app, one.contact), ..one }).collect())
}

pub async fn shown(app: &'static App, from: Member, asked: read::Query) -> Result<Transcript> {
    read::check(&asked.page, false)?;
    app.read(|view| {
        if !group::may_read(view, app, &from.card.core_id)? {
            refuse!("Agents on this machine are not allowed to read conversations. Allow it on the other one.");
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

/// A letter from here to a conversation of another machine, which has no title before that one answered.
pub fn letter(tx: &Tx, from: &Thread, to: Address, text: String) -> Result<Letter> {
    if let Some(why) = held(tx, from, &to.core_id)? {
        refuse!("{why}");
    }
    let machine = group::member(tx, &to.core_id)?.card.name;
    let to_title = to.thread_id.to_string();
    let letter = letters::new(tx, letters::name(), Origin::Agent, from, from, text);
    Ok(Letter { to, to_title, to_machine: machine, ..letter })
}

/// Everything that waits for a machine, the oldest first.
fn waiting(db: &Db, machine: &str) -> Result<Vec<Letter>> {
    let mut all = letters::all(db, "WHERE status = 'queued' AND data ->> '$.to.coreId' = ?1 ORDER BY seq", [machine])?;
    // Those of a child go with the news of it.
    all.retain(|letter| !letters::is_family(letter));
    Ok(all)
}

/// Gives a machine the letters for its conversations, and the names of those.
pub async fn hand_over(app: &'static App, machine: &Member) -> Result<HashSet<String>> {
    let id = &machine.card.core_id;
    let mut asked = HashSet::new();
    for letter in app.read(|view| waiting(view, id))? {
        asked.insert(letter.id.clone());
        let Some(sent) = app.write(|tx| leaving(tx, &letter))? else { continue };
        let answer = ask::ask::<ask::Deliver>(app, machine, &sent).await;
        app.write(|tx| match answer {
            Ok(receipt) => stand(tx, &letter.id, receipt),
            Err(crate::error::Error::Refused(why)) => letters::reject(tx, &letter, &why),
            Err(error) => Err(error),
        })?;
    }
    Ok(asked)
}

/// When to go to a machine again, if a letter still waits there or came since the last were `asked` about.
pub fn again(tx: &Tx, machine: &str, asked: &HashSet<String>) -> Result<Option<Time>> {
    let next = waiting(tx, machine)?.into_iter().map(|letter| {
        let later = SOON.max((tx.now - letter.created_at) / 2);
        if asked.contains(&letter.id) { tx.now + later } else { tx.now }
    });
    Ok(next.min())
}

/// A letter with what its conversation is now, unless it may not leave, or not yet.
fn leaving(tx: &mut Tx, letter: &Letter) -> Result<Option<Letter>> {
    let from = tx.find::<Thread>(letter.from.thread_id)?;
    let why = match &from {
        Some(from) => held(tx, from, &letter.to.core_id)?,
        None => Some("Thread archived or removed"),
    };
    let (Some(from), None) = (from, why) else {
        letters::reject(tx, letter, why.unwrap_or(REVOKED))?;
        return Ok(None);
    };
    let config = config(tx, from.id)?;
    if config.paused {
        return Ok(None);
    }
    let contact = ours(tx.app, directory::contact(tx, &from, config)?);
    let from = Correspondent {
        core_id: contact.core_id,
        thread_id: contact.thread_id,
        title: contact.title,
        machine: contact.machine,
        resources: contact.resources,
        status: contact.status,
        mode: contact.mode,
        project: contact.project,
        agent: Some(agent(&from)),
        branch: contact.branch,
    };
    Ok(Some(Letter { from, ..letter.clone() }))
}

fn stand(tx: &mut Tx, id: &str, receipt: Receipt) -> Result<()> {
    let Some(before) = letters::find(tx, id)?.filter(|letter| letter.status == LetterStatus::Queued) else {
        return Ok(());
    };
    let status = match receipt.status {
        State::Queued | State::Received | State::Uncertain => LetterStatus::Queued,
        State::Delivered => LetterStatus::Delivered,
        State::Expired => LetterStatus::Expired,
        State::Rejected => LetterStatus::Rejected,
    };
    let Receipt { to_title, to_project, error, .. } = receipt;
    let after = Letter { to_title, to_project, status, error, ..before.clone() };
    if after != before {
        letters::take_over(tx, &after)?;
        changed(tx, after.from.thread_id);
    }
    Ok(())
}

/// A machine does not answer: whoever wrote to it can see that.
pub fn unreachable(tx: &mut Tx, machine: &str) -> Result<()> {
    for letter in waiting(tx, machine)?.into_iter().filter(|letter| letter.error.is_none()) {
        let why = Some("Machine unreachable; retrying until expiry".into());
        changed(tx, letter.from.thread_id);
        letters::take_over(tx, &Letter { error: why, ..letter })?;
    }
    Ok(())
}

/// Nothing waits any more for a machine that is out of the group.
pub fn settle(tx: &mut Tx) -> Result<()> {
    for letter in letters::all(tx, "WHERE status = 'queued' AND data ->> '$.to.coreId' <> ?1", [HERE])? {
        if group::member(tx, &letter.to.core_id).is_err() {
            letters::reject(tx, &letter, REVOKED)?;
        }
    }
    Ok(())
}

/// A letter for a conversation here. The same one again only says how it stands.
pub async fn receive(app: &'static App, from: Member, letter: Letter) -> Result<Receipt> {
    let machine = &from.card.core_id;
    if letter.from.core_id != *machine || letter.to.core_id != app.keys.id {
        refuse!("message belongs to another core");
    }
    let text = letter.text.trim();
    let is_long = text.is_empty() || text.chars().count() > LONGEST || letter.from.title.chars().count() > TITLE;
    if is_long || [Some(&letter.id), letter.reply_to.as_ref()].into_iter().flatten().any(|id| id.len() > 100) {
        refuse!("letter: expected 1 to {LONGEST} characters under a short name");
    }
    app.write(|tx| {
        if let Some(known) = letters::find(tx, &letter.id)? {
            let ends = |it: &Letter| (it.from.thread_id, it.to.thread_id);
            let is_same = known.from.core_id == *machine && ends(&known) == ends(&letter);
            if !is_same || known.text != letter.text || known.reply_to != letter.reply_to {
                refuse!("message id already used for different content");
            }
            return Ok(receipt(app, known));
        }
        let to = tx.find::<Thread>(letter.to.thread_id)?.filter(|to| to.parent_thread_id.is_none());
        let Some(to) = to else { refuse!("recipient is unavailable or coordination is disabled") };
        if let Some(why) = refusal(tx, &to, machine)? {
            refuse!("{why}");
        }
        if letter.expires_at <= tx.now {
            refuse!("message expired or timestamps invalid");
        }
        let id = letter.id.clone();
        let project = to.project_id.map(|project| tx.find::<Project>(project)).transpose()?.flatten();
        let kept = Letter {
            origin: Origin::Agent,
            checkpoint: None,
            from: Correspondent { machine: from.card.name.clone(), ..letter.from },
            to: Address { core_id: HERE.into(), thread_id: to.id },
            to_title: to.title,
            to_project: project.map(|project| project.name),
            to_machine: group::own_name(),
            created_at: tx.now,
            expires_at: letter.expires_at.min(tx.now + FRESH),
            status: LetterStatus::Queued,
            error: None,
            answered: None,
            ..letter
        };
        post(tx, kept.clone())?;
        Ok(receipt(app, letters::find(tx, &id)?.unwrap_or(kept)))
    })
}

/// How a letter stands, for a machine that asks about it by its name.
pub async fn stands(app: &'static App, from: Member, Sent { id, from_thread_id }: Sent) -> Result<Receipt> {
    let letter = app.read(|view| letters::find(view, &id))?;
    let is_theirs = |it: &Letter| it.from.core_id == from.card.core_id && it.from.thread_id == from_thread_id;
    let Some(letter) = letter.filter(is_theirs) else { refuse!("unknown receipt") };
    Ok(receipt(app, letter))
}

fn receipt(app: &App, letter: Letter) -> Receipt {
    let status = match letter.status {
        LetterStatus::Queued => State::Received,
        LetterStatus::Delivered => State::Delivered,
        LetterStatus::Expired => State::Expired,
        LetterStatus::Rejected => State::Rejected,
    };
    Receipt {
        id: letter.id,
        from: Address { core_id: letter.from.core_id, thread_id: letter.from.thread_id },
        to: Address { core_id: app.keys.id.clone(), thread_id: letter.to.thread_id },
        to_title: letter.to_title.chars().take(TITLE).collect(),
        to_project: letter.to_project.map(|name| name.chars().take(TITLE).collect()),
        status,
        error: letter.error,
    }
}
