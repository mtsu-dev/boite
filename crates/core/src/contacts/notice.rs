//! What the conversation of an agent hears of what it asked a contact.

use super::{
    Known,
    answers::bare,
    copies, find, machines, operator, relations,
    requests::{self, Kept},
};
use crate::{
    error::Result,
    letters, projects,
    store::{Db, Tx},
    talk,
    team::far::dashed,
    words,
};
use api::{
    contacts::{Decider, Direction, Outcome, Outside, Request},
    letters::{Correspondent, Letter, Origin},
    talk::{Contact, LONGEST},
    threads::{Thread, ThreadStatus},
};
use std::time::Duration;

/// How long the answer waits for the conversation that asked.
const FRESH: Duration = Duration::from_secs(6 * 60 * 60);
/// How many conversations of an opened project the answer names.
const NAMED: usize = 20;

/// The conversation that asked hears what became of it, in a letter of its own core. So does the machine that had this
/// one ask.
pub fn tell_asker(tx: &mut Tx, request: &Kept, threads: &[Contact]) -> Result<()> {
    let shown = &request.shown;
    let is_own = shown.from.core_id == tx.app.keys.id;
    if !is_own || request.relay.asked_by.is_some() {
        machines::tell_asker(tx, request, threads)?;
    }
    if !is_own {
        return Ok(());
    }
    let Some(asker) = shown.from.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten() else {
        return Ok(());
    };
    if asker.archived {
        return Ok(());
    }
    let name = find(tx, &shown.core_id)?.map_or_else(|| shown.contact.clone(), |known| known.name.clone());
    let title = format!("Answer to your request to {name}");
    // Where the Operator stands between it and the contact, it sees none of what was opened.
    let is_kept_out = operator::hides(tx, asker.id)?;
    let said = body(shown, &name, threads, is_kept_out)?;
    let contact = Outside { core_id: shown.core_id.clone(), name };
    post(tx, (&shown.id, contact), request.own_end, title, &asker, said)
}

/// The conversation that asked hears that this never left the machines of its owner.
pub fn not_sent(tx: &mut Tx, request: &Kept) -> Result<()> {
    let shown = &request.shown;
    if shown.from.core_id != tx.app.keys.id {
        return machines::tell_asker(tx, request, &[]);
    }
    let Some(asker) = shown.from.thread_id.thread().map(|id| tx.find::<Thread>(id)).transpose()?.flatten() else {
        return Ok(());
    };
    let why = shown.reason.as_deref().unwrap_or("no reason given");
    let said = format!("Your request {} was not sent: {why}", shown.id);
    let contact = Outside { core_id: shown.core_id.clone(), name: "Contacts".into() };
    post(tx, (&shown.id, contact), true, "Your request to a contact".into(), &asker, said)
}

/// A conversation here reads of a request of a contact, in words of this core.
pub fn about(tx: &mut Tx, known: &Known, request: &str, title: String, to: &Thread, text: String) -> Result<()> {
    let contact = Outside { core_id: known.core_id.clone(), name: known.name.clone() };
    post(tx, (request, contact), false, title, to, text)
}

fn post(
    tx: &mut Tx,
    (request, contact): (&str, Outside),
    is_own_word: bool,
    title: String,
    to: &Thread,
    text: String,
) -> Result<()> {
    let end = request.parse().map_err(anyhow::Error::msg::<String>)?;
    let bare = bare(contact.core_id.clone(), end, words::start(&title, 200));
    let from = Correspondent { machine: contact.name.clone(), ..bare };
    let to_project = projects::of(tx, to)?.map(|project| project.name);
    let letter = letters::new(tx, letters::name(), Origin::Contact, to, to, words::start(&text, LONGEST));
    let contact = (!is_own_word).then_some(contact);
    talk::post(tx, Letter { from, contact, to_project, expires_at: tx.now + FRESH, ..letter })
}

fn body(shown: &Request, name: &str, threads: &[Contact], is_kept_out: bool) -> Result<String> {
    let who = match shown.decided_by {
        Some(Decider::Owner) => name.to_string(),
        Some(Decider::Bot) => format!("{name}'s Operator"),
        Some(Decider::Match | Decider::Concierge) => format!("{name}'s Boite automatically"),
        None => format!("{name}'s Boite"),
    };
    if shown.status != Outcome::Accepted {
        return Ok(format!("{who} refused your request: {}", shown.reason.as_deref().unwrap_or("no reason given")));
    }
    if let Some(relation) = &shown.relation {
        let at = format!("{}/{}", dashed(name), relation.remote.thread_id);
        let title = serde_json::to_string(&relation.remote.title)?;
        return Ok(format!("{who} put you in touch with {title} ({at}). Write to it with boite send {at} <text>."));
    }
    let project = serde_json::to_string(shown.project.as_ref().map_or("", |project| &project.name))?;
    let mut named = vec![];
    for one in threads.iter().take(NAMED) {
        let status = if one.status == ThreadStatus::Idle { String::new() } else { format!(", {}", word(one.status)?) };
        let title = serde_json::to_string(&one.title)?;
        named.push(format!("{title} ({}/{}{status})", dashed(&one.machine), one.thread_id));
    }
    let list = if named.is_empty() {
        "No thread of it can be reached yet.".to_string()
    } else {
        format!("Its threads: {}.", named.join("; "))
    };
    let how = if is_kept_out {
        format!(
            "To write to one, ask for it: boite threads ask --to {}/<thread-id> <what you need>; the Contacts mochis put \
             you in touch.",
            dashed(name)
        )
    } else {
        "Write to one with boite send <contact>/<thread-id> <text>; boite threads shows them.".into()
    };
    Ok(format!("{who} opened its project {project} to you. {list} {how}"))
}

fn word(status: ThreadStatus) -> Result<String> {
    Ok(serde_json::to_value(status)?.as_str().unwrap_or_default().into())
}

/// The request that a letter of this core is about.
fn of_letter(db: &Db, letter: &Letter) -> Result<Option<Kept>> {
    let id = letter.from.thread_id.as_str();
    Ok(requests::all(db)?
        .into_iter()
        .find(|request| request.shown.id == id && request.shown.core_id == letter.from.core_id))
}

/// Whether what it says still holds for the conversation that it is for.
pub fn told(db: &Db, letter: &Letter) -> Result<bool> {
    let to = &letter.to.thread_id;
    // Whoever asked reads the answer, and whoever was put in touch with it here what it asked.
    let is_to = |request: &Kept| match request.shown.direction {
        Direction::Out => request.shown.status != Outcome::Pending && request.shown.from.thread_id == *to,
        Direction::In => request.shown.relation.as_ref().is_some_and(|relation| relation.local.thread_id == *to),
    };
    let request = of_letter(db, letter)?.filter(is_to);
    // Without a name on it, it says that these are words of this core alone.
    Ok(request.is_some_and(|request| letter.contact.is_some() || request.own_end))
}

/// Whether it put the conversation that the letter is for in touch with another, which it still is, whichever machine of
/// the group keeps that.
pub fn made(db: &Db, letter: &Letter) -> Result<bool> {
    let Some(made) = of_letter(db, letter)?.and_then(|request| request.shown.relation) else { return Ok(false) };
    let to = &letter.to.thread_id;
    if relations::all(db)?.iter().any(|one| one.id == made.id && one.local.thread_id == *to) {
        return Ok(true);
    }
    let known = copies::met(db, &made.core_id)?;
    Ok(known.is_some_and(|known| known.joined.iter().any(|one| one.id == made.id && one.thread_id == *to)))
}
