//! Where a contact answers a conversation of another machine of the group, when nothing of that machine is open to it.
//! What the conversation [writes](super::carry) goes out as from a mailbox of this machine, and the letters that come
//! there are handed on. A mailbox ends with the contact, or with the place of the other machine in the group.

use super::{
    Known,
    ask::is_off_there,
    find,
    follow::Way,
    mail::{self, PLACE},
    reach::HEARS,
    relay::LIMIT,
    route::Asked,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group::{self, Member, ask, readers::admission},
    store::{Db, Tx},
    talk::{
        self,
        mail::{Receipt, Sent},
    },
    token,
};
use api::{
    Time,
    letters::{Address, Correspondent, End, Letter, LetterStatus},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};
use tokio::time::timeout;

pub const DOCUMENT: &str = "contacts:mailboxes";
/// How long it is known what came to one.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// How soon a machine is asked again to take a letter, at the least.
const SOON: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mailbox {
    pub id: End,
    /// Whose it is.
    source: Correspondent,
    /// The contact that writes to it.
    core_id: String,
    name: String,
    /// Since when that is one.
    contact_at: Time,
    /// The stay of the other machine in the group.
    stamp: String,
    /// When the conversation wrote last. The contact answers for a while from then.
    sent_at: Time,
}

fn all(db: &Db) -> Result<Vec<Mailbox>> {
    db.document(DOCUMENT)
}

fn is_admitted(db: &Db, app: &App, mailbox: &Mailbox) -> Result<bool> {
    let is_in = admission(db, app, &mailbox.source.core_id).is_ok_and(|now| now == mailbox.stamp);
    Ok(is_in && find(db, &mailbox.core_id)?.is_some_and(|known| known.added_at == mailbox.contact_at))
}

fn check(db: &Db, app: &App, mailbox: &Mailbox) -> Result<()> {
    if !is_admitted(db, app, mailbox)? {
        refuse!("route: mailbox admission ended");
    }
    if Time::now() > mailbox.sent_at + HEARS {
        refuse!("route: contact reply window ended");
    }
    Ok(())
}

/// The mailbox of a conversation for a contact it writes to.
pub fn open(tx: &mut Tx, source: Correspondent, known: &Known, sent_at: Time) -> Result<Mailbox> {
    let stamp = admission(tx, tx.app, &source.core_id)?;
    let mut all = all(tx)?;
    let is_it = |mailbox: &Mailbox| {
        let ends = (&mailbox.source.core_id, &mailbox.source.thread_id, &mailbox.core_id);
        ends == (&source.core_id, &source.thread_id, &known.core_id)
            && (&mailbox.stamp, mailbox.contact_at) == (&stamp, known.added_at)
    };
    let before = all.iter().position(is_it).map(|at| all.remove(at));
    let id = match &before {
        Some(before) => before.id.clone(),
        None => token::id::<32>(PLACE).parse().map_err(Error::Invalid)?,
    };
    let mailbox = Mailbox {
        id,
        source,
        core_id: known.core_id.clone(),
        name: known.name.clone(),
        contact_at: known.added_at,
        stamp,
        sent_at: before.map_or(sent_at, |before| before.sent_at.max(sent_at)),
    };
    all.push(mailbox.clone());
    tx.put_document(DOCUMENT, &all)?;
    Ok(mailbox)
}

fn found(db: &Db, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Letter>> {
    let sql = format!("SELECT data FROM mailbox_letters WHERE {sql}");
    let texts: Vec<String> = db.all(&sql, params, |row| row.get(0))?;
    texts.iter().map(|text| Ok(serde_json::from_str(text)?)).collect()
}

fn put(tx: &mut Tx, mailbox: &End, letter: &Letter) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO mailbox_letters (mailbox, id, data) VALUES (?1, ?2, ?3)";
    tx.execute(sql, (mailbox.as_str(), &letter.id, serde_json::to_string(letter)?))?;
    Ok(())
}

fn receipt(app: &App, letter: Letter) -> Receipt {
    talk::mail::receipt(app, letter)
}

/// Takes a letter that is for a mailbox, if it is, and hands it on at once. When the machine it is for is away it
/// waits here.
pub async fn receive(app: &'static App, known: &Known, letter: &Letter) -> Result<Option<Receipt>> {
    if !letter.to.thread_id.as_str().starts_with(PLACE) {
        return Ok(None);
    }
    let (mailbox, kept) = app.write(|tx| {
        let is_it = |mailbox: &Mailbox| mailbox.id == letter.to.thread_id && mailbox.core_id == known.core_id;
        let Some(mailbox) = all(tx)?.into_iter().find(is_it) else { refuse!("letter.to: unknown contact mailbox") };
        check(tx, app, &mailbox)?;
        let (from, source) = (mail::writer(tx, known, letter)?, &mailbox.source);
        let kept = Letter {
            checkpoint: None,
            from,
            to_title: source.title.clone(),
            to_project: source.project.clone(),
            to_machine: source.machine.clone(),
            status: LetterStatus::Queued,
            error: None,
            answered: None,
            contact: Some(mail::outside(known)),
            is_let_in: false,
            ..letter.clone()
        };
        if let Some(before) = found(tx, "mailbox = ?1 AND id = ?2", (mailbox.id.as_str(), &letter.id))?.pop() {
            mail::check_same(&before, &kept)?;
            return Ok((mailbox, before));
        }
        mail::check_times(tx.now, letter, talk::FRESH)?;
        put(tx, &mailbox.id, &kept)?;
        tx.execute("DELETE FROM mailbox_letters WHERE data ->> '$.createdAt' < ?1", [tx.now - KEPT])?;
        Ok((mailbox, kept))
    })?;
    let now = hand_on(app, &mailbox, kept).await?;
    if now.status == LetterStatus::Queued {
        app.write(|tx| group::call(tx, &mailbox.source.core_id))?;
    }
    Ok(Some(receipt(app, now)))
}

/// How one stands that came to a mailbox, if it did.
pub async fn stands(app: &'static App, known: &Known, asked: &Sent) -> Result<Option<Receipt>> {
    let found = app.read(|view| {
        for mailbox in all(view)?.into_iter().filter(|mailbox| mailbox.core_id == known.core_id) {
            let letter = found(view, "mailbox = ?1 AND id = ?2", (mailbox.id.as_str(), &asked.id))?.pop();
            if let Some(letter) = letter.filter(|letter| letter.from.thread_id == asked.from_thread_id) {
                return Ok(Some((mailbox, letter)));
            }
        }
        Ok(None)
    })?;
    let Some((mailbox, letter)) = found else { return Ok(None) };
    Ok(Some(receipt(app, hand_on(app, &mailbox, letter).await?)))
}

/// Gives a letter to the machine it is for. The same one again only asks how it stands there.
async fn hand_on(app: &'static App, mailbox: &Mailbox, letter: Letter) -> Result<Letter> {
    if !matches!(letter.status, LetterStatus::Queued | LetterStatus::Received | LetterStatus::Uncertain) {
        return Ok(letter);
    }
    let source = &mailbox.source;
    let to = Address { core_id: source.core_id.clone(), thread_id: source.thread_id.clone() };
    let asked = Asked {
        action: "return".into(),
        letter: Some(Letter { to, status: LetterStatus::Received, ..letter.clone() }),
        admission: Some(mailbox.contact_at),
        ..Asked::default()
    };
    let said = match app.read(|view| check(view, app, mailbox).and_then(|()| group::member(view, &source.core_id))) {
        Ok(_) if letter.expires_at <= Time::now() => Ok(Letter { status: LetterStatus::Expired, ..letter.clone() }),
        Ok(member) => match timeout(LIMIT, ask::ask::<ask::Route>(app, &member, &asked)).await {
            Ok(Ok(said)) => {
                let receipt: Receipt = serde_json::from_str(said.get())?;
                Ok(talk::mail::stood(&letter, receipt))
            }
            Ok(Err(error)) => Err(error),
            Err(_) => return Ok(letter),
        },
        Err(error) => Err(error),
    };
    let now = match said {
        Ok(now) => now,
        // Its owner turned contacts off there: it waits for them to be on again.
        Err(Error::Refused(why)) if !is_off_there(&why) => {
            Letter { status: LetterStatus::Rejected, error: Some(why), ..letter.clone() }
        }
        Err(Error::Refused(_) | Error::Unavailable(_)) => return Ok(letter),
        Err(error) => return Err(error),
    };
    if now != letter {
        app.write(|tx| put(tx, &mailbox.id, &now))?;
    }
    Ok(now)
}

/// What waits for conversations of a machine.
fn waiting(db: &Db, machine: &str) -> Result<Vec<(Mailbox, Letter)>> {
    let mut waiting = vec![];
    for mailbox in all(db)?.into_iter().filter(|mailbox| mailbox.source.core_id == machine) {
        let open = "mailbox = ?1 AND data ->> '$.status' = 'queued' ORDER BY data ->> '$.createdAt'";
        waiting.extend(found(db, open, [mailbox.id.as_str()])?.into_iter().map(|letter| (mailbox.clone(), letter)));
    }
    Ok(waiting)
}

/// Gives a machine all that waits here for it. Gives the names of those letters.
pub async fn hand_over(app: &'static App, member: &Member) -> Result<HashSet<String>> {
    let id = &member.card.core_id;
    let ended = app.read(|view| ended(view, app))?;
    for mailbox in ended.iter().filter(|mailbox| mailbox.source.core_id == *id) {
        let asked = Asked {
            action: "revoke".into(),
            id: Some(mailbox.source.thread_id.to_string()),
            core_id: Some(mailbox.core_id.clone()),
            admission: Some(mailbox.contact_at),
            ..Asked::default()
        };
        match ask::ask::<ask::Route>(app, member, &asked).await {
            Ok(_) | Err(Error::Refused(_)) => app.write(|tx| remove(tx, std::slice::from_ref(&mailbox.id)))?,
            Err(error) => return Err(error),
        }
    }
    let mut asked = HashSet::new();
    for (mailbox, letter) in app.read(|view| waiting(view, id))? {
        asked.insert(letter.id.clone());
        hand_on(app, &mailbox, letter).await?;
    }
    Ok(asked)
}

/// When to go to a machine again for those.
pub fn again(tx: &Tx, machine: &str, asked: &HashSet<String>) -> Result<Option<Time>> {
    if ended(tx, tx.app)?.iter().any(|mailbox| mailbox.source.core_id == machine) {
        return Ok(Some(tx.now));
    }
    let next = waiting(tx, machine)?.into_iter().map(|(_, letter)| {
        let later = SOON.max((tx.now - letter.created_at) / 2);
        if asked.contains(&letter.id) { tx.now + later } else { tx.now }
    });
    Ok(next.min())
}

/// Those whose contact is gone, or whose machine was out of the group since.
fn ended(db: &Db, app: &App) -> Result<Vec<Mailbox>> {
    let mut ended = vec![];
    for mailbox in all(db)? {
        if !is_admitted(db, app, &mailbox)? {
            ended.push(mailbox);
        }
    }
    Ok(ended)
}

fn remove(tx: &mut Tx, ids: &[End]) -> Result<()> {
    let mut all = all(tx)?;
    all.retain(|mailbox| !ids.contains(&mailbox.id));
    tx.put_document(DOCUMENT, &all)?;
    for id in ids {
        tx.execute("DELETE FROM mailbox_letters WHERE mailbox = ?1", [id.as_str()])?;
    }
    Ok(())
}

/// Those of the Boite before this one. Whether the other machine has a letter was not written down: it is given again.
pub fn take_over(tx: &mut Tx, mailboxes: &[Mailbox], letters: Vec<(End, Letter)>) -> Result<()> {
    tx.put_document(DOCUMENT, &mailboxes)?;
    letters.into_iter().try_for_each(|(mailbox, letter)| take(tx, &mailbox, letter))
}

fn take(tx: &mut Tx, mailbox: &End, letter: Letter) -> Result<()> {
    let status = match letter.status {
        LetterStatus::Received | LetterStatus::Uncertain => LetterStatus::Queued,
        settled => settled,
    };
    put(tx, mailbox, &Letter { status, ..letter })
}

/// The same later on: those that are not known here, unless they may have been forgotten since.
pub fn hear(tx: &mut Tx, letters: Vec<(End, Letter)>) -> Result<()> {
    let (all, now) = (all(tx)?, tx.now);
    for (mailbox, letter) in letters.into_iter().filter(|(_, letter)| now < letter.created_at + KEPT) {
        let is_open = all.iter().any(|one| one.id == mailbox);
        if is_open && found(tx, "mailbox = ?1 AND id = ?2", [mailbox.as_str(), &letter.id])?.is_empty() {
            take(tx, &mailbox, letter)?;
        }
    }
    Ok(())
}

/// The contact is reached at another machine, and writes to the same mailboxes from there.
pub fn follow(tx: &mut Tx, way: &Way) -> Result<()> {
    let mut all = all(tx)?;
    for mailbox in all.iter_mut().filter(|mailbox| mailbox.core_id == way.from) {
        (mailbox.core_id, mailbox.name) = (way.to.into(), way.name.into());
    }
    tx.put_document(DOCUMENT, &all)
}

/// A contact or a machine may have gone. A machine that is still there hears which mailboxes ended.
pub fn settle(tx: &mut Tx) -> Result<()> {
    let ended = ended(tx, tx.app)?;
    let (here, gone): (Vec<_>, Vec<_>) =
        ended.into_iter().partition(|mailbox| group::member(tx, &mailbox.source.core_id).is_ok());
    if !gone.is_empty() {
        remove(tx, &gone.into_iter().map(|mailbox| mailbox.id).collect::<Vec<_>>())?;
    }
    here.iter().try_for_each(|mailbox| group::call(tx, &mailbox.source.core_id))
}
