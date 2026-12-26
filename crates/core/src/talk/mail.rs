//! The letters between the conversations of two machines.
//!
//! A letter for another machine is a row like any other, that waits for a machine instead of a reader. The
//! machine gets it on a [visit](group::visit), keeps it as one of its own, and [says](tell) when it is read or never will
//! be. A word can get lost, and an older Boite says none: how a letter stands is asked as well, less and less often.

use super::{
    abroad::{REVOKED, TITLE, held, ours, refusal},
    config, directory,
    letter::agent,
    post,
    send::FRESH,
};
use crate::{
    App,
    agent::note_letter,
    contacts,
    error::{Result, log, refuse},
    group::{self, Member, ask, links},
    letters, projects,
    store::{Db, Tx},
    words::start,
};
use api::{
    DONE, Done, Time,
    letters::{Address, Correspondent, End, HERE, Letter, LetterStatus, Origin},
    talk::LONGEST,
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};

/// How soon a machine is asked again how a letter stands, at the least.
const SOON: Duration = Duration::from_secs(2);

/// How a letter stands at the machine it was for.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub id: String,
    pub from: Address,
    pub to: Address,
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
    pub id: String,
    pub from_thread_id: End,
}

/// A letter from here to a conversation of another machine, which has no title before that one answered.
pub fn letter(tx: &Tx, from: &Thread, to: Address, text: String) -> Result<Letter> {
    // What the owner allows comes first, then whether the machine is known at all, which has its own words.
    if let Some(why) = held(tx, from, &to.core_id)?.filter(|why| *why != REVOKED) {
        refuse!("{why}");
    }
    let machine = links::machine(tx, &to.core_id)?.card.name;
    let to_title = to.thread_id.to_string();
    let letter = letters::new(tx, letters::name(), Origin::Agent, from, from, text);
    Ok(Letter { to, to_title, to_machine: machine, status: LetterStatus::Queued, ..letter })
}

/// Everything that waits for a machine or for a reader there, or for a contact, the oldest first.
pub fn waiting(db: &Db, machine: &str) -> Result<Vec<Letter>> {
    let open = "WHERE status IN ('queued', 'received', 'uncertain') AND data ->> '$.to.coreId' = ?1 ORDER BY seq";
    let mut all = letters::all(db, open, [machine])?;
    // Those of a child go with the news of it, and nobody asks about a stale one.
    all.retain(|letter| !letters::is_family(letter) && letter.expires_at > Time::now());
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
    Ok(sender(tx, letter)?.map(|from| Letter { from, ..letter.clone() }))
}

/// Who writes a letter, as another machine reads it. None while it stays here, and for one that is sent back.
pub fn sender(tx: &mut Tx, letter: &Letter) -> Result<Option<Correspondent>> {
    let from = letter.from.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten();
    let why = match &from {
        // Its machine was allowed to start this conversation, and the answer is no new contact.
        Some(from) if letter.id == note_letter(from.id) => refusal(tx, from, &letter.to.core_id)?,
        Some(from) => held(tx, from, &letter.to.core_id)?,
        None => Some("Thread archived or removed"),
    };
    let (Some(from), None) = (from, why) else {
        letters::reject(tx, letter, why.unwrap_or(REVOKED))?;
        return Ok(None);
    };
    if config(tx, from.id)?.paused && letter.status == LetterStatus::Queued {
        return Ok(None);
    }
    card(tx, tx.app, &from).map(Some)
}

pub fn card(db: &Db, app: &App, from: &Thread) -> Result<Correspondent> {
    let contact = ours(app, directory::contact(db, from, config(db, from.id)?)?);
    Ok(Correspondent {
        core_id: contact.core_id,
        thread_id: contact.thread_id,
        title: contact.title,
        machine: contact.machine,
        resources: contact.resources,
        status: contact.status,
        mode: contact.mode,
        project: contact.project,
        agent: Some(agent(from)),
        branch: contact.branch,
        shared_thread: None,
    })
}

/// Tells the machine that a letter came from how it stands now.
pub fn tell(tx: &mut Tx, id: &str) -> Result<()> {
    let is_abroad = |letter: &Letter| letter.from.core_id != HERE && !contacts::is_outside(letter);
    let Some(letter) = letters::find(tx, id)?.filter(is_abroad) else { return Ok(()) };
    let Ok(machine) = links::machine(tx, &letter.from.core_id) else { return Ok(()) };
    let receipt = receipt(tx.app, letter);
    tx.then(move |app| {
        host::task::spawn(async move {
            if let Err(error) = ask::ask::<ask::Stood>(app, &machine, &receipt).await {
                log!(Debug, "{} has yet to ask how {} stands: {error:?}", machine.card.name, receipt.id);
            }
        });
    });
    Ok(())
}

/// The machine a letter went to says how it stands.
pub async fn heard(app: &'static App, from: Member, receipt: Receipt) -> Result<Done> {
    app.write(|tx| {
        let is_there = |it: &Letter| it.to.core_id == from.card.core_id && it.to.thread_id == receipt.to.thread_id;
        if letters::find(tx, &receipt.id)?.as_ref().is_some_and(is_there) {
            stand(tx, &receipt.id.clone(), receipt)?;
        }
        Ok(DONE)
    })
}

/// What a machine says of a letter it was sent.
pub fn stand(tx: &mut Tx, id: &str, receipt: Receipt) -> Result<()> {
    let is_open = |letter: &Letter| {
        matches!(letter.status, LetterStatus::Queued | LetterStatus::Received | LetterStatus::Uncertain)
    };
    // What is said of another letter says nothing of this one, which is asked about again.
    if receipt.id != id {
        return Ok(());
    }
    let Some(before) = letters::find(tx, id)?.filter(is_open) else { return Ok(()) };
    let after = stood(&before, receipt);
    if after != before {
        letters::take_over(tx, &after)?;
        letters::stirred(tx, &after);
    }
    Ok(())
}

/// A letter as it is after that.
pub fn stood(before: &Letter, receipt: Receipt) -> Letter {
    let status = match receipt.status {
        State::Queued | State::Received => LetterStatus::Received,
        State::Uncertain => LetterStatus::Uncertain,
        State::Delivered => LetterStatus::Delivered,
        State::Expired => LetterStatus::Expired,
        State::Rejected => LetterStatus::Rejected,
    };
    let Receipt { to_title, to_project, error, .. } = receipt;
    let (to_title, error) = (start(&to_title, TITLE), error.map(|error| start(&error, 500)));
    let to_project = to_project.map(|name| start(&name, TITLE));
    Letter { to_title, to_project, status, error, ..before.clone() }
}

/// A machine does not answer: whoever wrote to it can see that.
pub fn unreachable(tx: &mut Tx, machine: &str) -> Result<()> {
    let why = Some("Machine unreachable; retrying until expiry".to_string());
    for letter in waiting(tx, machine)?.into_iter().filter(|letter| letter.error != why) {
        let why = why.clone();
        letters::stirred(tx, &letter);
        letters::take_over(tx, &Letter { error: why, ..letter })?;
    }
    Ok(())
}

/// Nothing waits any more for a machine that is out of the group or linked no longer, or comes from it.
pub fn settle(tx: &mut Tx) -> Result<()> {
    let open = "WHERE status IN ('queued', 'received', 'uncertain') ORDER BY seq";
    let is_out = |tx: &Tx, letter: &Letter| {
        let mut ends = [&letter.from.core_id, &letter.to.core_id].into_iter().filter(|id| *id != HERE);
        !contacts::is_outside(letter) && ends.any(|id| links::machine(tx, id).is_err())
    };
    for letter in letters::all(tx, open, [])? {
        if letter.from.core_id != HERE
            && is_out(tx, &letter)
            && let Some(reader) = letter.to.thread_id.thread()
        {
            letters::recall(tx, reader)?;
        }
    }
    for letter in letters::all(
        tx,
        "WHERE status IN ('queued', 'received', 'uncertain') AND status <> 'uncertain' ORDER BY seq",
        [],
    )? {
        if is_out(tx, &letter) {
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
            let ends = |it: &Letter| (it.from.thread_id.clone(), it.to.thread_id.clone());
            let is_same = known.from.core_id == *machine && ends(&known) == ends(&letter);
            if !is_same || known.text != letter.text || known.reply_to != letter.reply_to {
                refuse!("message id already used for different content");
            }
            return Ok(receipt(app, known));
        }
        let to = letter.to.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten();
        let Some(to) = to else { refuse!("recipient is unavailable or coordination is disabled") };
        if let Some(why) = refusal(tx, &to, machine)? {
            refuse!("{why}");
        }
        if letter.expires_at <= tx.now {
            refuse!("message expired or timestamps invalid");
        }
        let id = letter.id.clone();
        let project = projects::of(tx, &to)?;
        let kept = Letter {
            origin: Origin::Agent,
            checkpoint: None,
            quiet: None,
            from: Correspondent { machine: from.card.name.clone(), ..letter.from },
            to: Address { core_id: HERE.into(), thread_id: to.id.into() },
            to_title: to.title,
            to_project: project.map(|project| project.name),
            to_machine: group::own_name(),
            created_at: tx.now,
            expires_at: letter.expires_at.min(tx.now + FRESH),
            status: LetterStatus::Received,
            error: None,
            answered: None,
            contact: None,
            is_let_in: false,
            ..letter
        };
        post(tx, kept.clone())?;
        Ok(receipt(app, letters::find(tx, &id)?.unwrap_or(kept)))
    })
}

/// How a letter stands, for a machine that asks about it by its name.
pub async fn stands(app: &'static App, from: Member, asked: Sent) -> Result<Receipt> {
    standing(app, &from.card.core_id, &asked)
}

pub fn standing(app: &'static App, machine: &str, Sent { id, from_thread_id }: &Sent) -> Result<Receipt> {
    let letter = app.read(|view| letters::find(view, id))?;
    let is_theirs = |it: &Letter| it.from.core_id == machine && it.from.thread_id == *from_thread_id;
    let Some(letter) = letter.filter(is_theirs) else { refuse!("unknown receipt") };
    Ok(receipt(app, letter))
}

pub fn receipt(app: &App, letter: Letter) -> Receipt {
    let status = match letter.status {
        LetterStatus::Queued | LetterStatus::Received => State::Received,
        LetterStatus::Uncertain => State::Uncertain,
        LetterStatus::Delivered => State::Delivered,
        LetterStatus::Expired => State::Expired,
        LetterStatus::Rejected => State::Rejected,
    };
    Receipt {
        id: letter.id,
        from: Address { core_id: letter.from.core_id, thread_id: letter.from.thread_id },
        to: Address { core_id: app.keys.id.clone(), thread_id: letter.to.thread_id },
        to_title: start(&letter.to_title, TITLE),
        to_project: letter.to_project.map(|name| start(&name, TITLE)),
        status,
        error: letter.error,
    }
}
