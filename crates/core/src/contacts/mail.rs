//! The letters between a conversation here and one of a contact. They are kept and asked about as those between the
//! machines of a group, and carried by the [link](super::link). What differs is what each side believes: a contact
//! says who writes, never what it may reach, nor who it is to the owner of this machine.

use super::{
    Known, UNKNOWN, ask, changed, copies, flags, held, mailboxes, notice, operations::Deliver, operator, own_face,
    reach, relay, shared, tell::AGAIN, tier,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group, letters, projects,
    store::{Db, Tx},
    talk::{self, abroad, mail},
};
use api::{
    Time,
    contacts::{LETTERS, Outside, SendHumanParams, TopicLetter, TopicPage, TopicParams},
    letters::{Address, Correspondent, HERE, Letter, LetterStatus, Mode, Origin},
    talk::{LONGEST, SendParams},
    threads::Thread,
};
use serde_json::json;
use std::{collections::HashSet, time::Duration};

/// How long a letter waits for a contact that is several machines: the one that answers for them may be off for days.
const LONG: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How far ahead the clock of a contact may be.
const AHEAD: Duration = Duration::from_secs(60);
/// What a [mailbox](super::mailboxes) is called.
pub const PLACE: &str = "cmb_";
const HUMAN: &str = "humanLetters";

/// Whether a letter has somebody else's words, or is about them.
pub fn is_outside(letter: &Letter) -> bool {
    letter.contact.is_some() || letter.origin == Origin::Contact
}

fn speaks_human(known: &Known) -> bool {
    known.capabilities.as_ref().is_some_and(|spoken| spoken.contains_key(HUMAN))
}

/// A letter to a conversation of a contact, by the agent of one here or by the owner in its name.
pub fn letter(tx: &mut Tx, from: &Thread, to: Address, text: String, origin: Origin) -> Result<Letter> {
    super::check(tx)?;
    let known = copies::met(tx, &to.core_id)?.ok_or_else(|| Error::Invalid(UNKNOWN.into()))?;
    if let Some(why) = abroad::held(tx, from, &to.core_id)? {
        refuse!("{why}");
    }
    match origin {
        Origin::ContactHuman if !speaks_human(&known) => refuse!("{NO_HUMAN}"),
        Origin::ContactHuman => {}
        _ => {
            tier::check_sender(tx, Some(&known), from)?;
            let is_joined = copies::joins(&known, from.id, &to.thread_id)
                || operator::joins(tx, &to.core_id, &from.id.into(), &to.thread_id)?;
            if !is_joined && operator::hides(tx, from.id)? {
                refuse!(
                    { "field": "to", "expected": "a thread in relation, or boite threads ask" },
                    "to: a contact's thread takes letters only from a thread the Contacts mochi put in touch with it; \
                     ask the mochi with boite threads ask"
                );
            }
        }
    }
    let shared_project_id = shared::address(tx, from, &to, None)?;
    reach::wrote(tx, from.id, &to.core_id)?;
    changed(tx);
    let is_long = match &known.through {
        Some(through) if through.since.is_none() => {
            let home = group::roster(tx)?.and_then(|roster| roster.bots_home);
            home.is_some_and(|home| home.0 == through.machine)
        }
        Some(_) => false,
        None => known.group.is_some() && !to.thread_id.as_str().starts_with(PLACE),
    };
    let expires_at = tx.now + if is_long { LONG } else { talk::FRESH };
    let letter = letters::new(tx, letters::name(), origin, from, from, text);
    Ok(Letter {
        to_title: to.thread_id.to_string(),
        to_machine: known.name.clone(),
        contact: Some(outside(&known)),
        status: LetterStatus::Queued,
        to,
        expires_at,
        shared_project_id,
        ..letter
    })
}

/// The owner writes to the agent of a contact, in the name of a conversation of theirs.
pub fn by_hand(tx: &mut Tx, asked: SendHumanParams) -> Result<Letter> {
    super::check(tx)?;
    let SendHumanParams { thread_id, to, text, request_id, reply_to } = asked;
    if copies::met(tx, &to.core_id)?.is_none() {
        refuse!("{NO_HUMAN}");
    }
    talk::send(tx, SendParams { thread_id, to, text, reply_to, request_id }, Origin::ContactHuman)
}

const NO_HUMAN: &str = "to.coreId: expected a contact with negotiated humanLetters version 1";

pub fn outside(known: &Known) -> Outside {
    Outside { core_id: known.core_id.clone(), name: known.name.clone() }
}

/// Gives a contact the letters for its conversations. Gives when to go on, if one still waits.
pub async fn hand_over(app: &'static App, known: &Known) -> Result<Option<Duration>> {
    let mut asked = HashSet::new();
    if !give(app, known, &mut asked).await? {
        return Ok(Some(AGAIN));
    }
    let next = app.write(|tx| mail::again(tx, &known.core_id, &asked))?;
    Ok(next.map(|at| (at - Time::now()).max(Duration::from_millis(1))))
}

/// The same for all those that a machine of the group is linked to. Gives the names of those letters.
pub async fn hand_through(app: &'static App, machine: &str) -> Result<HashSet<String>> {
    let mut asked = HashSet::new();
    for known in app.read(|view| copies::through(view, machine))? {
        if !give(app, &known, &mut asked).await? {
            let waiting = app.read(|view| mail::waiting(view, &known.core_id))?;
            asked.extend(waiting.into_iter().map(|letter| letter.id));
        }
    }
    Ok(asked)
}

/// When to go to a machine again for those.
pub fn again_through(tx: &Tx, machine: &str, asked: &HashSet<String>) -> Result<Option<Time>> {
    let mut next = None::<Time>;
    for known in copies::through(tx, machine)? {
        next = [next, mail::again(tx, &known.core_id, asked)?].into_iter().flatten().min();
    }
    Ok(next)
}

/// Gives it one after the other, for as long as it answers.
async fn give(app: &'static App, known: &Known, asked: &mut HashSet<String>) -> Result<bool> {
    let id = &known.core_id;
    for letter in app.read(|view| mail::waiting(view, id))? {
        asked.insert(letter.id.clone());
        let Some(sent) = app.write(|tx| leaving(tx, known, &letter))? else { continue };
        let answer = ask::ask::<Deliver>(app, known, &sent).await;
        let goes_on = app.write(|tx| match answer {
            Ok(receipt) => mail::stand(tx, &letter.id, receipt).map(|()| true),
            Err(Error::Refused(why)) => refused(tx, &letter, &why).map(|()| true),
            Err(_) => mail::unreachable(tx, id).map(|()| false),
        })?;
        if !goes_on {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A contact does not take a letter. It is for a conversation of another of its projects, perhaps, and goes by that then.
fn refused(tx: &mut Tx, letter: &Letter, why: &str) -> Result<()> {
    let last = letter.shared_project_id.as_deref().filter(|_| why == shared::ELSEWHERE);
    if let Some(last) = last
        && let Some(from) = letter.from.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten()
        && let Ok(next @ Some(_)) = shared::address(tx, &from, &letter.to, Some(last))
    {
        letters::take_over(tx, &Letter { shared_project_id: next, ..letter.clone() })?;
        return super::call(tx, &letter.to.core_id);
    }
    letters::reject(tx, letter, why)
}

/// A letter as it leaves: with what its conversation is now, and nothing of what this owner calls anybody.
fn leaving(tx: &mut Tx, known: &Known, letter: &Letter) -> Result<Option<Letter>> {
    let Some(from) = mail::sender(tx, letter)? else { return Ok(None) };
    let agent = from.agent.filter(|_| letter.origin != Origin::ContactHuman);
    let machine = own_face(tx)?;
    let from = shared::sender(tx, letter, Correspondent { agent, machine, ..from })?;
    Ok(Some(Letter { from, contact: None, to_machine: known.machine.clone(), ..letter.clone() }))
}

/// A conversation of this machine, as a contact reads it.
pub fn card(db: &Db, app: &App, thread: &Thread) -> Result<Correspondent> {
    let machine = own_face(db)?;
    Ok(Correspondent { machine, ..mail::card(db, app, thread)? })
}

/// The contact is gone: nothing goes to it any more.
pub fn forget(tx: &mut Tx, contact: &str) -> Result<()> {
    let mut unread = mail::waiting(tx, contact)?;
    unread.retain(|letter| letter.status != LetterStatus::Uncertain);
    unread.iter().try_for_each(|letter| letters::reject(tx, letter, super::GONE))
}

/// Who a contact says is there, under the name this owner gave it, and with no more words than a card has.
pub fn checked(core_id: &str, name: &str, there: Correspondent) -> Result<Correspondent> {
    let is_named = (1..=200).contains(&there.title.trim().chars().count());
    if there.core_id != core_id || !is_named || there.mode == Mode::Off {
        return Err(Error::Invalid("agent: invalid remote contact".into()));
    }
    let short = |text: Option<String>| text.filter(|text| text.chars().count() <= 200);
    let (project, agent, branch) = (short(there.project), short(there.agent), short(there.branch));
    let resources = if there.resources.chars().count() <= 500 { there.resources } else { String::new() };
    Ok(Correspondent { machine: name.into(), project, agent, branch, resources, ..there })
}

/// One for a conversation here. The same one again only says how it stands.
pub async fn receive(app: &'static App, from: Known, letter: Letter) -> Result<mail::Receipt> {
    if letter.to.core_id != app.keys.id {
        refuse!("message belongs to another core");
    }
    let is_long = letter.text.trim().is_empty() || letter.text.chars().count() > LONGEST;
    let ids = [Some(&letter.id), letter.reply_to.as_ref()];
    if is_long || ids.into_iter().flatten().any(|id| id.is_empty() || id.len() > 100) {
        return Err(Error::Invalid(format!("letter.text: expected 1 to {LONGEST} characters")));
    }
    if from.through.is_none() {
        if let Some(receipt) = mailboxes::receive(app, &from, &letter).await? {
            return Ok(receipt);
        }
        if let Some(receipt) = relay::deliver(app, &from, &letter).await? {
            return Ok(receipt);
        }
    }
    app.write(|tx| {
        let known = copies::again(tx, &from)?;
        let to = letter.to.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten();
        let to = to.filter(|to| to.parent_thread_id.is_none() && !to.is_private());
        let reached = match &to {
            Some(to) => reach::may_reach(tx, &known, to, &letter.from.thread_id)?,
            None => false,
        };
        let Some(to) = to.filter(|_| reached) else {
            refuse!("letter.to: not a thread of a project opened to you");
        };
        if let Some(why) = abroad::refusal(tx, &to, &known.core_id)? {
            refuse!("{why}");
        }
        let kept = believed(tx, &known, &to, letter.clone())?;
        if let Some(before) = letters::find(tx, &letter.id)? {
            check_same(&before, &kept)?;
            return Ok(mail::receipt(app, before));
        }
        check_times(tx.now, &letter, LONG)?;
        flags::check(tx, &kept, &outside(&known))?;
        talk::post(tx, kept.clone())?;
        changed(tx);
        Ok(mail::receipt(app, letters::find(tx, &kept.id)?.unwrap_or(kept)))
    })
}

/// Refuses another letter under the name of one that came.
pub fn check_same(before: &Letter, now: &Letter) -> Result<()> {
    let said = |it: &Letter| (it.from.core_id.clone(), it.from.thread_id.clone(), it.to.thread_id.clone(), it.origin);
    if said(before) != said(now) || before.text != now.text || before.reply_to != now.reply_to {
        refuse!("message id already used for different content");
    }
    Ok(())
}

/// Refuses one that is too old, or that waits for longer than it may.
pub fn check_times(now: Time, letter: &Letter, longest: Duration) -> Result<()> {
    let Letter { created_at, expires_at, .. } = *letter;
    if created_at > now + AHEAD || expires_at <= now || expires_at > created_at + longest {
        refuse!("message expired or timestamps invalid");
    }
    Ok(())
}

/// Who writes a letter, as far as a contact is believed.
pub fn writer(db: &Db, known: &Known, letter: &Letter) -> Result<Correspondent> {
    let from = checked(&known.core_id, &known.name, letter.from.clone())?;
    Ok(match letter.origin {
        Origin::ContactHuman if !speaks_human(known) => {
            refuse!("letter.origin: contact-human requires negotiated humanLetters support")
        }
        Origin::ContactHuman => Correspondent { agent: None, ..from },
        Origin::Agent => {
            tier::check_heard(db, Some(known), from.agent.as_deref())?;
            from
        }
        Origin::User | Origin::Result | Origin::Question | Origin::Resident | Origin::Contact => {
            refuse!("letter.origin: expected contact agent or attested contact-human")
        }
    })
}

/// A letter as this machine keeps it.
fn believed(tx: &Tx, known: &Known, to: &Thread, letter: Letter) -> Result<Letter> {
    shared::admit(tx, known, to, &letter)?;
    let from = writer(tx, known, &letter)?;
    let project = projects::of(tx, to)?;
    Ok(Letter {
        checkpoint: None,
        from,
        to: Address { core_id: HERE.into(), thread_id: to.id.into() },
        to_title: to.title.clone(),
        to_project: project.map(|project| project.name),
        to_machine: group::own_name(),
        created_at: tx.now,
        status: LetterStatus::Received,
        error: None,
        answered: None,
        contact: Some(outside(known)),
        is_let_in: false,
        ..letter
    })
}

/// How a letter stands, for a contact that asks about it by its name.
pub async fn stands(app: &'static App, from: Known, asked: mail::Sent) -> Result<mail::Receipt> {
    match mail::standing(app, &from.core_id, &asked) {
        Err(Error::Refused(_)) if from.through.is_none() => match mailboxes::stands(app, &from, &asked).await? {
            Some(receipt) => Ok(receipt),
            None => relay::stands(app, &from, &asked).await,
        },
        said => said,
    }
}

/// Why a letter of a contact is for this conversation no longer, when that is so. While contacts are off it waits.
pub fn kept_out(db: &Db, letter: &Letter, to: &Thread) -> Result<Option<&'static str>> {
    let contact = &letter.from.core_id;
    if letter.origin == Origin::Contact {
        return Ok((!notice::told(db, letter)?).then_some("The request it answers is gone"));
    }
    if let Some(why) = abroad::refusal(db, to, contact)? {
        return Ok(Some(why));
    }
    let Some(known) = copies::met(db, contact)? else { return Ok(Some(abroad::REVOKED)) };
    if shared::is_over(db, letter)? {
        return Ok(Some("The two projects belong together no longer"));
    }
    let reaches = reach::may_reach(db, &known, to, &letter.from.thread_id)?;
    Ok((!reaches).then_some("Project closed to this contact"))
}

/// Whether the agent of a conversation may read a letter of a contact now.
pub fn is_open(db: &Db, app: &App, letter: &Letter, to: &Thread) -> Result<bool> {
    let is_let_in = super::is_on(db) && kept_out(db, letter, to)?.is_none() && !held::waits(db, letter, to)?;
    Ok(is_let_in && held::may_enter(db, app, letter, to)?)
}

/// What two conversations in touch wrote to each other, the last first when a page is asked for `before`.
pub fn topic(db: &Db, asked: &TopicParams) -> Result<TopicPage> {
    let TopicParams { thread_id, core_id, remote_thread_id, before } = asked;
    if !operator::joins(db, core_id, thread_id, remote_thread_id)? {
        // It is no fault of whoever asks: they ended it meanwhile.
        return Err(Error::Because("threadId: expected an open contact conversation".into(), json!({})));
    }
    let sql = "SELECT seq, data FROM letters
                WHERE (sender = ?1 AND reader = ?2 AND data ->> '$.to.coreId' = ?3
                       OR sender = ?2 AND reader = ?1 AND data ->> '$.from.coreId' = ?3)
                  AND (?4 IS NULL OR seq < ?4) ORDER BY seq DESC LIMIT ?5";
    let params = (thread_id.as_str(), remote_thread_id.as_str(), core_id, before, LETTERS as i64 + 1);
    let mut found = db.all(sql, params, |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let more = found.len() > LETTERS;
    found.truncate(LETTERS);
    let read = |(seq, letter): (i64, String)| Ok(TopicLetter { seq, letter: serde_json::from_str(&letter)? });
    Ok(TopicPage { messages: found.into_iter().rev().map(read).collect::<Result<_>>()?, more })
}
