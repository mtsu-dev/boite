//! What the agents of two people find of each other and write once two of their projects belong together. A contact with
//! an association is reached through the ones of the project that asks, and in no other way any more: what is merely
//! open to it says nothing to a conversation of another project.

use super::{Kept, State, get, look, of_contact, of_project};
use crate::{
    App,
    contacts::{Known, operator, relations, remote::browsed},
    error::{Error, Result, refuse},
    store::{Db, View},
    talk::{directory::LISTED, read::Query},
};
use api::{
    ThreadId,
    letters::{Address, Correspondent, Letter},
    shared::{ReadAsked, Scope, ThreadRef},
    talk::{Contact, Match, Transcript},
    threads::Thread,
};
use futures_util::future::join_all;

const NOT_ALLOWED: &str = "not an allowed thread of this source project association";
/// What the other side says of a letter that is for a conversation of another of its projects.
pub const ELSEWHERE: &str = "letter.sharedProjectId: expected the exact associated source and destination";

/// Whether a contact is reached through its associations alone.
pub fn has_one(db: &Db, contact: &str) -> Result<bool> {
    let is_made = |kept: &Kept| matches!(kept.state, State::Active | State::Revoked);
    Ok(of_contact(db, contact)?.iter().any(is_made))
}

/// A contact that has one asks through it.
pub fn refuse_plain(db: &Db, contact: &str) -> Result<()> {
    if has_one(db, contact)? {
        refuse!("operation: associated projects require scoped contact.project queries");
    }
    Ok(())
}

/// Those that the project of a conversation has with a contact.
fn scopes(db: &Db, thread: ThreadId, contact: &str) -> Result<Vec<Kept>> {
    let Some(project) = db.get::<Thread>(thread)?.project_id else { return Ok(vec![]) };
    let mut all = of_project(db, project)?;
    all.retain(|kept| kept.contact == contact && kept.state == State::Active);
    Ok(all)
}

/// Whether the project of a conversation and one of a contact belong together.
pub fn belongs(db: &Db, thread: ThreadId, contact: &str) -> Result<bool> {
    for kept in scopes(db, thread, contact)? {
        if kept.is_active(db)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn scope(thread_id: ThreadId, kept: &Kept) -> Scope {
    Scope { thread_id, shared_project_id: kept.shared.id.clone() }
}

/// What of the other side was found, and those that did not say all they have.
async fn everywhere<T, F>(
    app: &'static App,
    thread: ThreadId,
    contacts: &[Known],
    ask: impl Fn(Scope) -> F,
    theirs: impl Fn(&Known, T) -> bool,
) -> Result<(Vec<T>, Vec<String>)>
where
    F: Future<Output = Result<(Vec<T>, bool)>>,
    T: Clone,
{
    let (mut found, mut away) = (vec![], vec![]);
    for known in contacts {
        let of = app.read(|view| scopes(view, thread, &known.core_id))?;
        let all = join_all(of.iter().map(|kept| ask(scope(thread, kept)))).await;
        // One that ended while the others answered says nothing.
        let still = app.read(|view| scopes(view, thread, &known.core_id))?;
        let all = of.iter().zip(all).filter(|(kept, _)| still.iter().any(|now| now.shared.id == kept.shared.id));
        let mut is_away = false;
        for (_, answer) in all {
            match answer {
                Ok((entries, all_there)) => {
                    is_away |= !all_there;
                    found.extend(entries.into_iter().filter(|one| theirs(known, one.clone())).take(LISTED));
                }
                Err(_) => is_away = true,
            }
        }
        if is_away {
            away.push(known.name.clone());
        }
    }
    Ok((found, away))
}

/// The conversations that one here reaches through the associations of its project.
pub async fn directory(app: &'static App, thread: ThreadId, of: &[Known]) -> Result<(Vec<Contact>, Vec<String>)> {
    let ask = async |scope: Scope| {
        let found = look::all_threads(app, true, &scope).await?;
        let agents = found.threads.into_iter().map(|one| one.agent).collect();
        Ok((agents, found.unavailable.is_empty()))
    };
    everywhere(app, thread, of, ask, |known, one: Contact| one.core_id == known.core_id).await
}

pub async fn search(
    app: &'static App,
    thread: ThreadId,
    words: &[String],
    of: &[Known],
) -> Result<(Vec<Match>, Vec<String>)> {
    let query = words.join(" ");
    let ask = async |scope: Scope| {
        let found = look::all_matches(app, true, &scope, query.clone()).await?;
        Ok((found.matches, found.unavailable.is_empty()))
    };
    everywhere(app, thread, of, ask, |known, one: Match| one.contact.core_id == known.core_id).await
}

/// What was said in one of theirs.
pub async fn read(app: &'static App, thread: ThreadId, contact: &str, asked: Query) -> Result<Transcript> {
    for kept in app.read(|view| scopes(view, thread, contact))? {
        let Some(target) = ThreadRef::called(kept.remote().clone(), &asked.thread_id) else { continue };
        let wanted = ReadAsked { target, page: asked.page.clone() };
        match look::one_thread(app, true, &scope(thread, &kept), wanted).await {
            Err(Error::Refused(why)) if why.contains(look::NOT_SHARED) => {}
            answer => return answer,
        }
    }
    refuse!("target.threadId: {NOT_ALLOWED}")
}

/// Which of those that contacts answered with may still be named to a conversation. Whoever answers last can be a while,
/// and an owner ends in that time what another one answered by.
pub fn still(view: &View, thread: ThreadId) -> Result<impl Fn(&Contact) -> bool + use<>> {
    let met = operator::in_touch(view, thread)?;
    let (by_one, plain) = parted(view, browsed(view, thread)?)?;
    let mut places = vec![];
    for known in by_one {
        places.extend(scopes(view, thread, &known.core_id)?.iter().map(|kept| kept.remote().clone()));
    }
    Ok(move |one: &Contact| match &one.shared_thread {
        Some(there) => places.contains(&there.project),
        None => {
            plain.iter().any(|known| known.core_id == one.core_id)
                || met.iter().any(|other| other.core_id == one.core_id && other.thread_id == one.thread_id)
        }
    })
}

/// The association that a letter to a contact goes by, after `last` if that one was not it. None for a contact without
/// any, or for two conversations that are in touch by themselves.
pub fn address(db: &Db, from: &Thread, to: &Address, last: Option<&str>) -> Result<Option<String>> {
    if !has_one(db, &to.core_id)? || relations::between(db, &to.core_id, &from.id.into(), &to.thread_id)?.is_some() {
        return Ok(None);
    }
    let mut all = scopes(db, from.id, &to.core_id)?;
    // The id says when it is on another machine of theirs, and on which.
    all.retain(|kept| ThreadRef::called(kept.remote().clone(), &to.thread_id).is_some());
    let mut all = all.into_iter().map(|kept| kept.shared.id);
    let next = match last {
        Some(last) => all.by_ref().skip_while(|id| id != last).nth(1),
        None => all.next(),
    };
    match next {
        Some(id) => Ok(Some(id)),
        None => refuse!("to: expected an allowed thread of this source project association"),
    }
}

/// How a letter that goes by an association says which conversation it is from.
pub fn sender(db: &Db, letter: &Letter, from: Correspondent) -> Result<Correspondent> {
    let Some(id) = &letter.shared_project_id else { return Ok(from) };
    let place = ThreadRef::new(get(db, id)?.local().clone(), from.thread_id.clone());
    Ok(Correspondent { shared_thread: Some(Box::new(place)), ..from })
}

/// Whether a letter of a contact with associations goes by one that still is, between the right two projects.
pub fn admit(db: &Db, known: &Known, to: &Thread, letter: &Letter) -> Result<()> {
    let contact = &known.core_id;
    let place = letter.from.shared_thread.as_deref();
    let is_scoped = letter.shared_project_id.is_some() || place.is_some();
    let is_related = relations::between(db, contact, &to.id.into(), &letter.from.thread_id)?.is_some();
    if !has_one(db, contact)? || (is_related && !is_scoped) {
        return if is_scoped { refuse!("letter.sharedProjectId: association unavailable") } else { Ok(()) };
    }
    let kept = super::owner::theirs(db, contact, letter.shared_project_id.as_deref())?;
    kept.check_active(db)?;
    let from = ThreadRef::called(kept.remote().clone(), &letter.from.thread_id);
    let is_of = to.project_id.is_some_and(|project| project.to_string() == kept.project);
    if place.is_none() || place != from.as_ref() || !is_of { refuse!("{ELSEWHERE}") } else { Ok(()) }
}

/// Whether the association that a letter here came by is still one.
pub fn is_over(db: &Db, letter: &Letter) -> Result<bool> {
    let Some(id) = &letter.shared_project_id else { return Ok(false) };
    Ok(!get(db, id)?.is_active(db)?)
}

/// Those of some contacts that are reached by association, then the others.
pub fn parted(view: &View, contacts: Vec<Known>) -> Result<(Vec<Known>, Vec<Known>)> {
    let (mut by_one, mut others) = (vec![], vec![]);
    for known in contacts {
        if has_one(view, &known.core_id)? { by_one.push(known) } else { others.push(known) }
    }
    Ok((by_one, others))
}
