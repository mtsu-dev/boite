//! Operator, the mochi of the contacts. What the agents of other people ask of this machine goes through its
//! conversation, and so does what an agent here asks of nobody in particular: it [settles](settle) the one and
//! [sends](act::forward) the other on. What it may not decide alone it draws as a [card](cards), which only the owner
//! answers. As long as there is one, no other conversation sees more of a contact than who it is in touch with.

mod act;
mod cards;
mod chat;
mod former;
mod hears;
mod settle;
mod touch;
mod view;
mod work;

pub use cards::{APPROVALS, CARDS, DECLINED, accept, closed, is_card, resume, withdraw};
pub use chat::{asked as mentioned, catch_up, leaves, part};
pub use former::{Former, did, take_over};
pub use hears::{NONE, asked, came, flagged, left, trusted};
pub use settle::{Answer, connect, pending, route, settle};
pub use touch::in_touch;
pub use work::Outcome as Worked;

use super::{find, machines, relations, requests, tell_all};
use crate::{
    error::{Error, Result, refuse},
    group,
    mochis::{self, Fact},
    router::Routes,
    store::{Db, Tx},
    words::start,
};
use api::{
    Method, MochiId, ThreadId,
    contacts::{
        self, AskOwner, Bot, Connect, CutOffAccess, Direction, Forward, Judge, OfferProject, ReadChat, Relation, Reply,
        Request, See, StartWork, TurnDown, Work,
    },
    letters::End,
    threads::Thread,
};

/// What the contacts were told of it last.
const TOLD: &str = "contacts:operator";
/// The longest it is woken with.
const LONGEST: usize = 6000;

#[derive(Clone, Copy)]
pub struct Operator {
    pub mochi: MochiId,
    /// Its conversation.
    pub thread: ThreadId,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<See, _>(view::see);
    routes.read::<ReadChat>(chat::read);
    routes.write::<Reply>(chat::reply);
    routes.call::<Work, _>(work::work);
    routes.write::<Forward>(act::forward);
    routes.write::<Connect>(act::connect);
    routes.call::<StartWork, _>(act::start);
    routes.write::<OfferProject>(act::share);
    routes.write::<AskOwner>(act::ask_owner);
    routes.write::<TurnDown>(act::turn_down);
    routes.write::<CutOffAccess>(act::cut);
    routes.write::<Judge>(act::judge);
}

impl From<Operator> for contacts::Mochi {
    fn from(Operator { mochi, thread }: Operator) -> Self {
        Self { agent_id: mochi.to_string(), thread_id: thread.to_string() }
    }
}

/// The one that is not put away, nor its conversation.
pub fn living(db: &Db) -> Result<Option<Operator>> {
    let Some(mochi) = mochis::operator(db)? else { return Ok(None) };
    let (mochi, thread) = (mochi.profile.id, mochi.thread());
    let is_open = db.find::<Thread>(thread)?.is_some_and(|thread| !thread.archived);
    Ok(is_open.then_some(Operator { mochi, thread }))
}

/// Whether a conversation is its own.
pub fn is_it(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(living(db)?.is_some_and(|operator| operator.thread == thread))
}

/// Whether it stands between a conversation and the contacts: there is one, and that conversation is not its own.
pub fn hides(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(living(db)?.is_some_and(|operator| operator.thread != thread))
}

/// Nobody else does what it does, whoever holds the token of its conversation.
fn check<M: Method>(db: &Db, thread: ThreadId) -> Result<Operator> {
    if let Some(operator) = living(db)?.filter(|operator| operator.thread == thread) {
        return Ok(operator);
    }
    let whose = "the Contacts mochi's thread";
    refuse!({ "field": "threadId", "expected": whose }, "{}: only {whose} calls this", M::NAME)
}

/// Something happened that it has to settle. Without one, nothing is told. A `key` tells one event once.
pub fn wake(tx: &mut Tx, key: String, text: &str) -> Result<()> {
    let Some(Operator { mochi, .. }) = living(tx)? else { return Ok(()) };
    mochis::tell(tx, mochi, Fact { key, text: start(text, LONGEST), ..Fact::default() })
}

/// Whether what the owners settled joins a conversation here and one of a contact: the two are in touch, or one is the
/// Operator of its side, which hears from those that it, or the other, has to do with.
pub fn joins(db: &Db, contact: &str, local: &End, remote: &End) -> Result<bool> {
    let theirs = relations::all(db)?.into_iter().filter(|one| one.core_id == contact).collect::<Vec<Relation>>();
    if theirs.iter().any(|one| one.local.thread_id == *local && one.remote.thread_id == *remote) {
        return Ok(true);
    }
    let is_ours = living(db)?.is_some_and(|operator| *local == operator.thread);
    let is_theirs =
        find(db, contact)?.and_then(|known| known.shown.bot).is_some_and(|bot| bot.thread_id == remote.as_str());
    let asked = |way: Direction, by: &End| -> Result<bool> {
        let is_it = |one: &Request| one.direction == way && one.core_id == contact && one.from.thread_id == *by;
        Ok(requests::all(db)?.iter().any(|one| is_it(&one.shown)))
    };
    let of_ours = is_ours
        && (is_theirs || theirs.iter().any(|one| one.remote.thread_id == *remote) || asked(Direction::In, remote)?);
    Ok(of_ours
        || is_theirs && (theirs.iter().any(|one| one.local.thread_id == *local) || asked(Direction::Out, local)?))
}

/// What a contact is told of it: where its own mochi writes to.
pub fn shown(db: &Db) -> Result<Option<Bot>> {
    let Some(Operator { thread, .. }) = living(db)? else { return Ok(None) };
    let title = db.find::<Thread>(thread)?.map(|thread| start(&thread.title, 200)).unwrap_or_default();
    Ok(Some(Bot { thread_id: thread.to_string(), title }))
}

/// A mochi changed. The contacts hear of this one when it comes, goes, or has another name.
pub fn moved(tx: &mut Tx) -> Result<()> {
    let has_contacts = !super::list(tx)?.is_empty();
    if !has_contacts && group::roster(tx)?.is_none() {
        return Ok(());
    }
    let now = shown(tx)?;
    if tx.document::<Option<Bot>>(TOLD)? == now {
        return Ok(());
    }
    tx.put_document(TOLD, &now)?;
    machines::settle(tx)?;
    super::changed(tx);
    if !has_contacts {
        return Ok(());
    }
    catch_up(tx)?;
    tell_all(tx)
}

/// What a person, or the mochi, is told of an error.
fn why(error: &Error) -> String {
    error.problem().message
}
