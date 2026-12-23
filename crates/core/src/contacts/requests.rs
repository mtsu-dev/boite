//! What agents ask of each other's owners: to write to a conversation, to have one started, or for a project. One that
//! an agent here asks goes to the contact at once, and what became of it comes back as a letter. One of a contact waits
//! here until the owner decided.

use super::{
    Known, call, changed,
    copies::{self, Through},
    find, list,
    machines::{self, Relay},
    mail,
    notice::tell_asker,
    operator::{self, Operator},
    reach, relations, repository, tier,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    group,
    router::Ctx,
    store::{Db, Tx},
    talk,
    team::far::dashed,
    timers, token, words,
};
use api::{
    ThreadId, Time,
    contacts::{AskParams, DECIDED, Decider, Direction, FollowUp, Outcome, Request, Target, Want},
    is_false,
    letters::{Address, Correspondent, LetterStatus, Origin},
    none,
    talk::{LONGEST, SendParams},
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BTreeSet, path::Path, time::Duration};

pub const DOCUMENT: &str = "contacts:requests";
/// How many wait at once, for each contact and each way.
pub const MOST: usize = 32;
/// How long one waits for a contact that is several machines.
const LONG: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// What the Boite of a contact can do that settles more than projects.
const MODERN: &str = "contactsBot";

/// A request as this machine keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    #[serde(flatten)]
    pub shown: Request,
    /// The contact has yet to hear of it, or of what became of it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pending_send: bool,
    /// The name it has at the contact that sent it.
    #[serde(default, skip_serializing_if = "none")]
    pub remote_id: Option<String>,
    /// It was taken back, and the contact may have it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pending_cancel: bool,
    /// This core gave it up by itself: what is said of it is no word of the contact.
    #[serde(default, skip_serializing_if = "is_false")]
    pub own_end: bool,
    #[serde(flatten)]
    pub relay: Relay,
}

impl Kept {
    pub fn new(shown: Request) -> Self {
        let relay = Relay::default();
        Self { shown, pending_send: true, remote_id: None, pending_cancel: false, own_end: false, relay }
    }

    fn waits(&self) -> bool {
        self.shown.status == Outcome::Pending || self.pending_send || self.pending_cancel || self.relay.waits()
    }

    fn decided_at(&self) -> Time {
        self.shown.decided_at.unwrap_or(self.shown.created_at)
    }

    pub fn is_out_to(&self, contact: &str) -> bool {
        self.shown.direction == Direction::Out && self.shown.core_id == contact
    }

    /// What is shown of it.
    pub fn view(self, db: &Db) -> Result<Request> {
        Ok(self.seen(operator::living(db)?))
    }

    /// Nobody but the owner settles one of a contact where there is no Operator, though there was one when it came.
    fn seen(self, operator: Option<Operator>) -> Request {
        let is_theirs = self.shown.direction == Direction::In && self.shown.status == Outcome::Pending;
        Request { stage: self.shown.stage.filter(|_| operator.is_some() || !is_theirs), ..self.shown }
    }

    /// Whether the conversation of the Operator shows it: what it sent on for another one, and what it settled.
    fn is_of(&self, operator: &Operator) -> bool {
        match self.shown.direction {
            Direction::Out => self.shown.forwarded_at.is_some() && self.shown.from.thread_id != operator.thread,
            Direction::In => self.shown.decided_by == Some(Decider::Bot),
        }
    }
}

pub fn all(db: &Db) -> Result<Vec<Kept>> {
    db.document(DOCUMENT)
}

/// Keeps all that wait and the last that were decided, and tells the conversations that asked for those that moved.
pub fn keep(tx: &mut Tx, requests: Vec<Kept>) -> Result<()> {
    let before = all(tx)?;
    let (mut after, mut decided): (Vec<_>, Vec<_>) = requests.into_iter().partition(Kept::waits);
    decided.sort_by_key(|request| Reverse(request.decided_at()));
    decided.truncate(DECIDED);
    after.append(&mut decided);
    tx.put_document(DOCUMENT, &after)?;
    let (mut moved, operator) = (BTreeSet::new(), operator::living(tx)?);
    for request in after.iter().filter(|request| !before.contains(request)) {
        let Request { from, direction, .. } = &request.shown;
        let is_asked_here = *direction == Direction::Out && from.core_id == tx.app.keys.id;
        moved.extend(from.thread_id.thread().filter(|_| is_asked_here));
        moved.extend(operator.filter(|operator| request.is_of(operator)).map(|operator| operator.thread));
    }
    moved.into_iter().for_each(|thread| talk::changed(tx, thread));
    changed(tx);
    Ok(())
}

/// Changes one, if it is still there.
pub fn edit(tx: &mut Tx, id: &str, change: impl FnOnce(&mut Kept)) -> Result<Option<Kept>> {
    let mut requests = all(tx)?;
    let Some(request) = requests.iter_mut().find(|request| request.shown.id == id) else { return Ok(None) };
    change(request);
    let request = request.clone();
    keep(tx, requests)?;
    Ok(Some(request))
}

/// Those that wait, the oldest first, then the last that were decided.
pub fn shown(db: &Db) -> Result<Vec<Request>> {
    let operator = operator::living(db)?;
    let is_pending = |request: &Kept| request.shown.status == Outcome::Pending;
    let (mut pending, mut decided): (Vec<_>, Vec<_>) = all(db)?.into_iter().partition(is_pending);
    pending.sort_by_key(|request| request.shown.created_at);
    decided.sort_by_key(|request| Reverse(request.decided_at()));
    decided.truncate(DECIDED);
    Ok(pending.into_iter().chain(decided).map(|request| request.seen(operator)).collect())
}

/// What a conversation asked, the oldest first. That of the Operator has what it settled too, at the time it did.
pub fn of_thread(db: &Db, thread: ThreadId) -> Result<Vec<Request>> {
    let operator = operator::living(db)?;
    let is_own = |one: &Kept| one.shown.direction == Direction::Out && one.shown.from.thread_id == thread;
    let is_shown = |one: &Kept| {
        is_own(one) || operator.as_ref().is_some_and(|operator| operator.thread == thread && one.is_of(operator))
    };
    let at = |one: &Kept| match one.shown.direction {
        _ if is_own(one) => one.shown.created_at,
        Direction::Out => one.shown.forwarded_at.unwrap_or(one.shown.created_at),
        Direction::In => one.decided_at(),
    };
    let mut requests = all(db)?;
    requests.retain(is_shown);
    requests.sort_by_key(at);
    let more = requests.len().saturating_sub(DECIDED);
    Ok(requests.into_iter().skip(more).map(|request| request.seen(operator)).collect())
}

/// Who may ask, as the contact reads it.
pub fn asker(db: &Db, app: &App, thread: ThreadId) -> Result<Correspondent> {
    super::check(db)?;
    let thread = db.get::<Thread>(thread)?;
    let config = talk::config(db, thread.id)?;
    if thread.archived || config.mode == api::letters::Mode::Off {
        refuse!("recipient is unavailable or coordination is disabled");
    }
    if !config.remote {
        refuse!("threadId: cross-machine coordination is disabled for this thread");
    }
    if config.paused {
        refuse!("coordination paused by the owner");
    }
    tier::check_sender(db, None, &thread)?;
    mail::card(db, app, &thread)
}

pub async fn ask(Ctx { app, .. }: Ctx, asked: AskParams) -> Result<Request> {
    let cwd = app.read(|view| {
        asker(view, app, asked.thread_id)?;
        Ok(view.get::<Thread>(asked.thread_id)?.cwd)
    })?;
    let git_remote = repository::remote(Path::new(&cwd));
    if let Some(home) = app.read(|view| machines::through(view, app))? {
        return machines::leave(app, &home, asked, git_remote).await;
    }
    app.write(|tx| {
        let from = asker(tx, app, asked.thread_id)?;
        match follow_up(tx, &asked, &from)? {
            Some(said) => Ok(said),
            None => file(tx, asked, from, git_remote, name()),
        }
    })
}

/// A contact by its name, whatever its capitals and spaces, or by its id.
pub fn named(db: &Db, name: &str) -> Result<Option<Known>> {
    Ok(list(db)?.into_iter().find(|known| is_called(known, name)))
}

fn is_called(known: &Known, name: &str) -> bool {
    let (name, own) = (name.trim().to_lowercase(), known.name.to_lowercase());
    known.core_id == name || own == name || dashed(&own) == name
}

pub fn contact(db: &Db, name: &str) -> Result<Known> {
    if let Some(known) = named(db, name)? {
        return Ok(known);
    }
    if let Some((known, through)) = elsewhere(db, name)? {
        let machine = group::member(db, &through.machine)?.card.name;
        refuse!(
            "contact: {} is linked to {machine}, another machine of this group: ask from a thread there. From here a \
             thread writes to those that boite threads list shows of {0}",
            known.name
        );
    }
    Err(Error::Invalid(format!("contact: {name} is not one of this core's contacts; see boite threads contacts")))
}

fn elsewhere(db: &Db, name: &str) -> Result<Option<(Known, Through)>> {
    let of = |known: Known| known.through.clone().map(|through| (known, through));
    Ok(copies::everybody(db)?.into_iter().filter(|known| is_called(known, name)).find_map(of))
}

/// The conversation that `<contact>/<id>` names.
fn target(db: &Db, asked: &AskParams) -> Result<Option<(Known, Target)>> {
    let Some(target) = asked.target.as_deref().map(str::trim).filter(|target| !target.is_empty()) else {
        return Ok(None);
    };
    let parts = target.rsplit_once('/').and_then(|(name, id)| Some((name, id.parse().ok()?)));
    let Some((name, thread_id)) = parts.filter(|(name, _)| !name.is_empty()) else {
        return Err(Error::Invalid("target: expected <contact>/<thread-id>".into()));
    };
    Ok(Some((contact(db, name)?, Target { thread_id, title: None })))
}

/// The words for a conversation that this one is in touch with are a letter: nobody has to allow them again.
fn follow_up(tx: &mut Tx, asked: &AskParams, from: &Correspondent) -> Result<Option<Request>> {
    if asked.want.is_some_and(|want| want != Want::Talk) {
        return Ok(None);
    }
    let Some((known, to)) = target(tx, asked).ok().flatten() else { return Ok(None) };
    let is_other = |name: &String| !name.is_empty() && !named(tx, name).is_ok_and(|other| other == Some(known.clone()));
    if asked.contact.as_ref().is_some_and(is_other) {
        return Ok(None);
    }
    let Some(relation) = relations::between(tx, &known.core_id, &from.thread_id, &to.thread_id)? else {
        return Ok(None);
    };
    let text = words::text("text", &asked.text, LONGEST, true)?;
    let letter = talk::send(
        tx,
        SendParams {
            thread_id: asked.thread_id,
            to: Address { core_id: known.core_id.clone(), thread_id: to.thread_id.clone() },
            text: text.clone(),
            reply_to: None,
            request_id: token::id::<24>("ask_"),
        },
        Origin::Agent,
    )?;
    let is_refused = letter.status == LetterStatus::Rejected;
    let why = letter.error.as_deref().unwrap_or("The letter was rejected");
    Ok(Some(Request {
        want: Some(Want::Talk),
        target: Some(Target { title: Some(relation.remote.title.clone()), ..to }),
        status: if is_refused { Outcome::Refused } else { Outcome::Accepted },
        reason: is_refused.then(|| words::start(why, 500)),
        follow_up: Some(FollowUp { letter_id: letter.id, status: Some(letter.status) }),
        relation: (!is_refused).then_some(relation),
        decided_at: Some(tx.now),
        ..new(tx, Direction::Out, Some(&known), from.clone(), text)
    }))
}

fn name() -> String {
    token::id::<24>("creq_")
}

/// One that nothing is known of yet but who asks. An agent here can ask without the name of a contact.
pub fn new(tx: &Tx, direction: Direction, known: Option<&Known>, from: Correspondent, text: String) -> Request {
    Request {
        id: name(),
        direction,
        core_id: known.map(|known| known.core_id.clone()).unwrap_or_default(),
        contact: known.map(|known| known.name.clone()).unwrap_or_default(),
        want: None,
        target: None,
        stage: None,
        approved: None,
        plan: None,
        relation: None,
        from,
        text,
        git_remote: None,
        created_at: tx.now,
        status: Outcome::Pending,
        follow_up: None,
        project: None,
        reason: None,
        decided_by: None,
        decided_at: None,
        forwarded_at: None,
    }
}

/// Keeps one under the name that it was given, here or on another machine of the group.
pub fn file(tx: &mut Tx, asked: AskParams, from: Correspondent, git: Option<String>, id: String) -> Result<Request> {
    let mut text = words::text("text", &asked.text, LONGEST, true)?;
    let target = target(tx, &asked)?;
    let mut to = asked.contact.as_deref().filter(|name| !name.is_empty()).map(|name| contact(tx, name)).transpose()?;
    if let (Some((named, _)), Some(to)) = (&target, &to)
        && named.core_id != to.core_id
    {
        return Err(Error::Invalid("target: names another contact than contact".into()));
    }
    to = to.or_else(|| target.as_ref().map(|(known, _)| known.clone()));
    if to.is_none()
        && let Some((first, rest)) = text.split_once(char::is_whitespace)
        && let Some(known) = named(tx, first)?
    {
        // As it was asked before a contact had an option of its own.
        (to, text) = (Some(known), rest.trim().into());
    }
    let want = asked.want.unwrap_or(if target.is_some() { Want::Talk } else { Want::Thread });
    let target = target.map(|(_, target)| target);
    let new = new(tx, Direction::Out, to.as_ref(), from, text);
    let request = Request { id, want: Some(want), target, git_remote: git, ..new };
    let Some(known) = to else { return operator::left(tx, request) };
    refuse_full(tx, &known)?;
    let (request, mut requests) = (Kept::new(request), all(tx)?);
    requests.push(request.clone());
    keep(tx, requests)?;
    if request.shown.from.core_id == tx.app.keys.id {
        reach::wrote(tx, asked.thread_id, &known.core_id)?;
    }
    say(tx, &known)?;
    request.view(tx)
}

/// Refuses a contact whose Boite would not understand what is asked of it, or that has enough to answer.
pub fn refuse_full(db: &Db, known: &Known) -> Result<()> {
    if known.capabilities.as_ref().is_none_or(|able| !able.contains_key(MODERN)) {
        refuse!("contact: {} runs an older Boite; ask its owner to update", known.name);
    }
    let waits = |other: &&Kept| other.is_out_to(&known.core_id) && other.shown.status == Outcome::Pending;
    if all(db)?.iter().filter(waits).count() >= MOST {
        refuse!("at most {MOST} requests may wait at {}; wait for an answer", known.name);
    }
    Ok(())
}

/// The contact hears it as soon as it can. One that is several machines may take days, and not more.
pub fn say(tx: &mut Tx, known: &Known) -> Result<()> {
    if known.group.is_some() {
        timers::set(tx, &timers::Timer::Asks, tx.now + LONG)?;
    }
    call(tx, &known.core_id)
}

/// Those that a contact of several machines did not hear in time are over.
pub fn late(tx: &mut Tx) -> Result<()> {
    let (now, mut requests, mut over) = (tx.now, all(tx)?, vec![]);
    let mut next = None::<Time>;
    for request in requests.iter_mut().filter(|request| request.pending_send || request.pending_cancel) {
        if find(tx, &request.shown.core_id)?.is_none_or(|known| known.group.is_none()) {
            continue;
        }
        let is_ask = request.shown.direction == Direction::Out && !request.pending_cancel;
        let until = if is_ask { request.shown.created_at } else { request.decided_at() } + LONG;
        if now < until {
            next = Some(next.map_or(until, |next| next.min(until)));
            continue;
        }
        (request.pending_send, request.pending_cancel) = (false, false);
        if is_ask && request.shown.status == Outcome::Pending {
            let why = format!("Not delivered: {} stayed unreachable for 7 days", request.shown.contact);
            (request.shown.status, request.shown.reason) = (Outcome::Refused, Some(why));
            (request.shown.decided_at, request.own_end) = (Some(now), true);
            over.push(request.clone());
        }
    }
    keep(tx, requests)?;
    if let Some(next) = next {
        timers::set(tx, &timers::Timer::Asks, next)?;
    }
    over.iter().try_for_each(|request| tell_asker(tx, request, &[]))
}

/// The owner calls the contact something else.
pub fn rename(tx: &mut Tx, contact: &str, name: &str) -> Result<()> {
    let mut requests = all(tx)?;
    for request in requests.iter_mut().filter(|request| request.shown.core_id == contact) {
        request.shown.contact = name.into();
        if let Some(relation) = &mut request.shown.relation {
            relation.contact = name.into();
        }
    }
    keep(tx, requests)
}

/// The contact is gone, and all that was asked with it.
pub fn forget(tx: &mut Tx, contact: &str) -> Result<()> {
    let mut requests = all(tx)?;
    requests.retain(|request| request.shown.core_id != contact);
    keep(tx, requests)
}
