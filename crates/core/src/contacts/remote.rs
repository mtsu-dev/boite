//! What the agents of two people see of each other: a contact those of the projects that are open to it, and one here
//! those that its contacts opened, beside the ones it is in touch with.

use super::{
    Known,
    ask::ask,
    face, get, is_on, list,
    mail::checked,
    operations::{Directory, Read, Search},
    reach, relations, shared,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group,
    group::ask::Operation,
    store::{Db, View},
    talk::{self, abroad, directory, read},
    words::start,
};
use api::{
    ThreadId, contacts,
    letters::{Correspondent, Mode},
    none,
    talk::{Contact, Match, Transcript},
    threads::{Thread, ThreadParams},
};
use futures_util::future::join_all;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// A text that has a key or a password in it, going by how one is written down.
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    let key = r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----";
    let names = "password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key";
    let field = format!(r#"(?:^|[\s{{,])\s*["']?(?:[\w.-]*[_-])?(?:{names})["']?\s*[:=]\s*\S+"#);
    Regex::new(&format!("(?i){key}|{field}")).expect("written here")
});
const WITHHELD: &str = "[Shared file policy withheld credential-like text]";
const EXCERPT: usize = 400;
const FIELDS: [&str; 6] = ["title", "project", "branch", "agent", "resources", "chat"];

/// Another person reads this text whole, or not at all.
pub fn veiled(text: String) -> String {
    if SECRET.is_match(&text) { WITHHELD.into() } else { text }
}

pub fn veil(contact: Contact) -> Contact {
    Contact {
        title: veiled(contact.title),
        resources: veiled(contact.resources),
        project: contact.project.map(veiled),
        agent: veiled(contact.agent),
        branch: contact.branch.map(veiled),
        ..contact
    }
}

/// Asks for what several machines of a contact have, and for how many of those are away.
#[derive(Default, Serialize, Deserialize)]
pub struct Asked {
    #[serde(default, skip_serializing_if = "none")]
    words: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "none")]
    partial: Option<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum Listed<T> {
    Part { entries: Vec<T>, unavailable: u16 },
    All(Vec<T>),
}

impl<T> Listed<T> {
    fn new(asked: &Asked, mut entries: Vec<T>) -> Self {
        entries.truncate(directory::LISTED);
        if asked.partial == Some(1) { Self::Part { entries, unavailable: 0 } } else { Self::All(entries) }
    }

    fn parts(self) -> (Vec<T>, u16) {
        match self {
            Self::Part { entries, unavailable } => (entries, unavailable),
            Self::All(entries) => (entries, 0),
        }
    }
}

// What a contact asks of this machine.

/// The conversations of the projects that are open to a contact, the last to move first.
fn open(db: &Db, app: &App, known: &Known) -> Result<Vec<(Thread, Contact)>> {
    let mut found = vec![];
    let machine = face(db)?.unwrap_or_else(group::own_name);
    for grant in known.grants.iter().filter(|grant| grant.machine.is_none()) {
        let sql = "WHERE NOT archived AND parent IS NULL AND project = ?1 ORDER BY updated DESC";
        for thread in db.rows::<Thread>(sql, [&grant.project_id])? {
            let config = talk::config(db, thread.id)?;
            if config.mode == Mode::Off || !config.remote || thread.is_private() {
                continue;
            }
            let contact = veil(directory::contact(db, &thread, config)?);
            let (core_id, title) = (app.keys.id.clone(), start(&contact.title, 200));
            found.push((thread, Contact { core_id, machine: machine.clone(), title, ..contact }));
        }
    }
    found.sort_by_key(|(_, contact)| std::cmp::Reverse(contact.active_at));
    found.truncate(directory::LISTED);
    Ok(found)
}

/// Those of one project, for the answer that opens it.
pub fn of_project(db: &Db, app: &App, known: &Known, project: &str) -> Result<Vec<Contact>> {
    let is_of = |thread: &Thread| thread.project_id.is_some_and(|id| id.to_string() == project);
    Ok(open(db, app, known)?.into_iter().filter(|(thread, _)| is_of(thread)).map(|(_, contact)| contact).collect())
}

pub async fn listed(app: &'static App, from: Known, asked: Asked) -> Result<Listed<Contact>> {
    let found = app.read(|view| {
        shared::refuse_plain(view, &from.core_id)?;
        open(view, app, &get(view, &from.core_id)?)
    })?;
    Ok(Listed::new(&asked, found.into_iter().map(|(_, contact)| contact).collect()))
}

pub async fn searched(app: &'static App, from: Known, asked: Asked) -> Result<Listed<Match>> {
    let words = directory::words(&asked.words.as_deref().unwrap_or_default().join(" "))?;
    app.read(|view| {
        shared::refuse_plain(view, &from.core_id)?;
        let known = get(view, &from.core_id)?;
        let (readable, closed): (Vec<_>, Vec<_>) =
            open(view, app, &known)?.into_iter().partition(|(thread, _)| reach::may_read(&known, thread));
        let contacts = |all: Vec<(Thread, Contact)>| all.into_iter().map(|(_, contact)| contact).collect::<Vec<_>>();
        let mut found = directory::find(view, contacts(readable), &words, &directory::Chat::Veiled(veiled))?;
        found.extend(directory::find(view, contacts(closed), &words, &directory::Chat::Closed)?);
        Ok(Listed::new(&asked, directory::best(found)))
    })
}

pub async fn shown(app: &'static App, from: Known, asked: read::Query) -> Result<Transcript> {
    read::check(&asked.page, false)?;
    app.read(|view| {
        shared::refuse_plain(view, &from.core_id)?;
        let known = get(view, &from.core_id)?;
        let found = open(view, app, &known)?.into_iter().find(|(thread, _)| asked.thread_id == thread.id);
        let Some((thread, contact)) = found else {
            refuse!("read.threadId: not a thread of a project opened to you");
        };
        if !reach::may_read(&known, &thread) {
            refuse!("read.threadId: this owner has not let you read the conversations of that project (readThreads)");
        }
        read::transcript(view, contact, &asked.page, veiled)
    })
}

// What an agent here asks of the contacts.

/// One of theirs, with no more words than it may have, under the name this owner gave them.
pub fn theirs(known: &Known, there: Contact) -> Result<Contact> {
    let card = Correspondent {
        core_id: there.core_id,
        thread_id: there.thread_id,
        title: there.title,
        machine: there.machine,
        resources: there.resources,
        status: there.status,
        mode: there.mode,
        project: there.project,
        agent: Some(there.agent),
        branch: there.branch,
        shared_thread: None,
    };
    let card = checked(known, card)?;
    Ok(Contact {
        core_id: card.core_id,
        thread_id: card.thread_id,
        title: card.title,
        machine: card.machine,
        resources: card.resources,
        project: card.project,
        agent: card.agent.unwrap_or_default(),
        branch: card.branch,
        shared_thread: None,
        ..there
    })
}

/// The contacts that the agent of a conversation may write to, with the projects that each opened.
pub fn people(view: &View, ThreadParams { thread_id }: ThreadParams) -> Result<Vec<contacts::Listed>> {
    view.get::<Thread>(thread_id)?;
    let config = talk::config(view, thread_id)?;
    if config.mode == Mode::Off || !config.remote || !is_on(view) {
        return Ok(vec![]);
    }
    let listed = |known: Known| {
        let relations = relations::destinations(view, thread_id, &known)?;
        let shown = super::shown(view.app, view, &known)?;
        Ok(contacts::Listed {
            name: shown.name,
            core_id: shown.core_id,
            projects: shown.offers.into_iter().map(|offer| offer.name).collect(),
            link: shown.link,
            relations: Some(relations).filter(|relations| !relations.is_empty()),
        })
    };
    list(view)?.into_iter().map(listed).collect()
}

/// The contacts that a conversation reaches.
pub fn reached(view: &View, thread: ThreadId) -> Result<Vec<Known>> {
    if !is_on(view) {
        return Ok(vec![]);
    }
    let thread = view.get::<Thread>(thread)?;
    let mut all = list(view)?;
    let mut why = Ok(());
    all.retain(|known| match abroad::held(view, &thread, &known.core_id) {
        Ok(held) => held.is_none(),
        Err(error) => {
            why = Err(error);
            false
        }
    });
    why.map(|()| all)
}

/// What came of asking several: what each has, and the names of those that did not say all.
struct Found<T> {
    said: Vec<(Known, Vec<T>)>,
    unavailable: Vec<String>,
}

async fn everywhere<O, T>(app: &'static App, thread: ThreadId, asked: &Asked, contacts: Vec<Known>) -> Result<Found<T>>
where
    O: Operation<Body = Asked, Answer = Listed<T>>,
{
    let all = join_all(contacts.iter().map(|known| ask::<O>(app, known, asked))).await;
    // Who may be asked can have changed while they answered.
    let still = app.read(|view| reached(view, thread))?;
    let mut found = Found { said: vec![], unavailable: vec![] };
    for (known, answer) in contacts.into_iter().zip(all) {
        if !still.iter().any(|other| other.core_id == known.core_id) {
            continue;
        }
        let (entries, away) = match answer.map(Listed::parts) {
            Ok(parts) => parts,
            Err(Error::Refused(why)) if asked.words.is_some() => {
                found.unavailable.push(format!("{} ({why})", known.name));
                continue;
            }
            Err(_) => {
                found.unavailable.push(known.name.clone());
                continue;
            }
        };
        if away > 0 {
            found.unavailable.push(format!("{} ({away} of its machines did not answer)", known.name));
        }
        found.said.push((known, entries));
    }
    Ok(found)
}

/// The conversations of contacts that one here may write to.
pub async fn directory(app: &'static App, thread: ThreadId) -> Result<(Vec<Contact>, Vec<String>)> {
    let contacts = app.read(|view| reached(view, thread))?;
    if contacts.is_empty() {
        return Ok((vec![], vec![]));
    }
    let asked = Asked { partial: Some(1), words: None };
    let (by_one, contacts) = app.read(|view| shared::parted(view, contacts))?;
    let others = everywhere::<Directory, Contact>(app, thread, &asked, contacts);
    let (others, by_one) = tokio::join!(others, shared::directory(app, thread, &by_one));
    let Found { said, mut unavailable } = others?;
    let (mut agents, away) = by_one?;
    unavailable.extend(away);
    for (known, entries) in &said {
        match entries.iter().map(|one| theirs(known, one.clone())).collect::<Result<Vec<_>>>() {
            Ok(theirs) => agents.extend(theirs),
            Err(_) => unavailable.push(known.name.clone()),
        }
    }
    // One in touch with another is so whatever is opened, and whether its machine answers or not.
    for one in app.read(|view| in_touch(view, thread))? {
        if !agents.iter().any(|known| known.core_id == one.core_id && known.thread_id == one.thread_id) {
            agents.push(one);
        }
    }
    Ok((agents, unavailable))
}

fn in_touch(view: &View, thread: ThreadId) -> Result<Vec<Contact>> {
    let reached = reached(view, thread)?;
    let theirs = relations::all(view)?
        .into_iter()
        .filter(|one| one.local.thread_id == thread && reached.iter().any(|known| known.core_id == one.core_id));
    let shown = theirs.map(|one| Contact {
        core_id: one.remote.core_id,
        thread_id: one.remote.thread_id,
        title: one.remote.title,
        machine: one.contact,
        resources: one.remote.resources,
        status: one.remote.status,
        mode: one.remote.mode,
        project: one.remote.project,
        agent: one.remote.agent.unwrap_or_default(),
        branch: one.remote.branch,
        active_at: Some(one.created_at),
        last_completed_at: None,
        project_archived: false,
        paused: false,
        shared_thread: None,
    });
    Ok(shown.collect())
}

/// Whether a contact shows no more of what it found than it may.
pub fn check_match(one: &Match) -> Result<()> {
    let is_short = one.excerpts.len() <= 3 && one.excerpts.iter().all(|it| it.chars().count() <= EXCERPT);
    if !is_short || one.matched.iter().any(|field| !FIELDS.contains(&field.as_str())) {
        refuse!("match.excerpts: expected up to three short excerpts");
    }
    Ok(())
}

/// Those that have some words.
pub async fn search(app: &'static App, thread: ThreadId, words: &[String]) -> Result<(Vec<Match>, Vec<String>)> {
    let contacts = app.read(|view| reached(view, thread))?;
    if contacts.is_empty() {
        return Ok((vec![], vec![]));
    }
    let asked = Asked { partial: Some(1), words: Some(words.to_vec()) };
    let (by_one, contacts) = app.read(|view| shared::parted(view, contacts))?;
    let others = everywhere::<Search, Match>(app, thread, &asked, contacts);
    let (others, by_one) = tokio::join!(others, shared::search(app, thread, words, &by_one));
    let Found { said, mut unavailable } = others?;
    let (mut matches, away) = by_one?;
    unavailable.extend(away);
    for (known, entries) in said {
        let checked = entries.into_iter().map(|one| {
            check_match(&one)?;
            Ok(Match { contact: theirs(&known, one.contact)?, ..one })
        });
        match checked.collect::<Result<Vec<_>>>() {
            Ok(theirs) => matches.extend(theirs),
            Err(_) => unavailable.push(known.name.clone()),
        }
    }
    Ok((matches, unavailable))
}

/// What was said in one, if its owner lets others read it.
pub async fn look(app: &'static App, thread: ThreadId, core_id: &str, asked: read::Query) -> Result<Transcript> {
    let known = app.read(|view| {
        super::check(view)?;
        get(view, core_id)
    })?;
    if app.read(|view| shared::has_one(view, core_id))? {
        return shared::read(app, thread, core_id, asked).await;
    }
    let wanted = asked.thread_id.clone();
    let found = ask::<Read>(app, &known, &asked).await.map_err(|error| match error {
        Error::Refused(why) => Error::Refused(format!("{} ({why}) did not answer the read", known.name)),
        _ => Error::Refused(format!("{} did not answer the read", known.name)),
    })?;
    // What it takes to ask has to be there still when the answer is.
    app.read(|view| match abroad::held(view, &view.get(thread)?, core_id)? {
        Some(why) => refuse!("target: {why}"),
        None => super::check(view),
    })?;
    if found.contact.thread_id != wanted {
        refuse!("{} did not answer the read", known.name);
    }
    read::given(theirs(&known, found.contact.clone())?, found, &asked.page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_with_a_key_is_withheld_whole() {
        for text in [
            "it is\npassword: hunter2",
            "API_KEY=abc",
            "{\"my-token\": \"abc\"}",
            "-----BEGIN RSA PRIVATE KEY-----\nMII",
            "export AWS_SECRET=x",
        ] {
            assert_eq!(veiled(text.into()), WITHHELD, "{text}");
        }
        for text in ["the password is wrong", "a token of thanks", "count tokens: 5"] {
            assert_eq!(veiled(text.into()), text);
        }
    }
}
