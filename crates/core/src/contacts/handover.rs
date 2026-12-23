//! The machine that a group chose for its mochis speaks for all of it, and the contacts of the others come over to it.
//! The one that is linked to a contact [hands](super::handing) it over, and this machine signs that the contact is to
//! [follow](super::follow) it. The contact is one of this machine once the two spoke with each other: until then it
//! stays with the other, and nothing changes for anybody.

use super::{
    Known, MOST, call, card, change, edit, find, fingerprint,
    follow::{self, Place},
    free, funnel, hello, invite, keep, list, messages,
    offer::{Answer, Asked, Batch, Of, Offer, Since, Touch},
    own, reach, relations,
    requests::{self, Kept},
    shown,
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    group::{self, Member},
    store::{Db, Tx},
    token,
};
use api::{
    Time,
    contacts::{ContactParams, Direction, Grant, Link, Outcome, Role},
};
use serde::{Deserialize, Serialize};
use std::{mem, time::Duration};
use tokio::time::{Instant, timeout};

/// Those that are on their way here.
pub const COMING: &str = "contacts:incoming";
/// Those that came, and from whom.
pub const TAKEN: &str = "contacts:handed";
const TAKEN_KEPT: usize = 256;
/// How long one has to come, unless this machine called it already.
const PATIENCE: Duration = Duration::from_secs(60 * 60);
/// How long this machine tries to reach one. The machine that asks for it waits a little longer.
const PROBE: Duration = Duration::from_millis(3500);
/// How long the messages of the owners may take to come after the contact, each time.
const INBOX: Duration = Duration::from_secs(5 * 60);
const CLOSED: &str = "No longer shared with this contact";

/// One that is on its way.
#[derive(Clone, Serialize, Deserialize)]
pub struct Coming {
    from: String,
    at: Time,
    contact: Known,
    requests: Vec<Kept>,
    #[serde(default, skip_serializing_if = "api::none")]
    relations: Option<Vec<Touch>>,
    /// This machine is to call it there.
    #[serde(default, skip_serializing_if = "api::none")]
    url: Option<String>,
    /// It did, so the contact may have followed.
    #[serde(default, skip_serializing_if = "api::is_false")]
    dialed: bool,
}

/// One that came.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    core_id: String,
    from: String,
    admission: Time,
    /// What was open to it there, as far as that machine said.
    #[serde(default)]
    grants: Vec<Grant>,
    #[serde(default)]
    relation_ids: Vec<String>,
    /// It was a contact of this machine already, which stays one whatever the other says.
    #[serde(default, skip_serializing_if = "api::none")]
    merged_into: Option<Time>,
}

/// Where the messages of a contact go, for as long as the machine before sends some.
pub struct Inbox {
    id: String,
    since: Time,
    until: Instant,
}

impl Coming {
    fn is(&self, contact: &str, from: &Member) -> bool {
        self.contact.core_id == contact && self.from == from.card.core_id
    }

    fn is_awaited(&self, now: Time) -> bool {
        self.dialed || now < self.at + PATIENCE
    }

    /// The contact as this machine is to know it.
    fn known(&self, app: &App) -> Known {
        let mut known = Known { sync_pending: 1, announced: None, ..self.contact.clone() };
        known.fingerprint = fingerprint::fingerprint([&app.keys.public, &known.public_key]);
        known.role = if self.url.is_some() { Role::Guest } else { Role::Host };
        known.url.clone_from(&self.url);
        (known.link, known.lan) = (Link::Offline, false);
        known
    }
}

/// Another machine of the group has something to say of a contact that is to go from one of the two to the other.
pub async fn hear(app: &'static App, from: Member, asked: Asked) -> Result<Answer> {
    match asked {
        Asked::Hand(offer) => return hand(app, &from, *offer).await,
        Asked::Messages(Batch { contact, inbox, messages }) => {
            let since = app.read(|view| Ok(find(view, &contact)?.map(|known| known.added_at)))?;
            let key = (from.card.core_id.clone(), contact.clone());
            let mut inboxes = app.contacts.inboxes.lock();
            let open = inboxes.get_mut(&key).filter(|open| open.id == inbox && open.until > Instant::now());
            let Some(open) = open.filter(|open| Some(open.since) == since) else {
                refuse!("hand.messages: this contact is not on its way from {}", from.card.name);
            };
            open.until = Instant::now() + INBOX;
            drop(inboxes);
            app.write(|tx| messages::adopt(tx, &contact, messages))?;
        }
        Asked::Dial(Of { contact }) => dial(app, &from, contact).await?,
        Asked::Cancel(Since { contact, admission }) => app.write(|tx| cancel(tx, &from, contact, admission))?,
        Asked::Pending(Since { contact, admission }) => {
            let known = app.read(|view| find(view, &contact))?;
            let handing = Some(known.is_some_and(|known| known.added_at == admission));
            return Ok(Answer { handing, ..Answer::default() });
        }
        Asked::Other => refuse!("hand.action: this machine does not know what is asked of it here. Update it."),
    }
    Ok(Answer { ok: true, ..Answer::default() })
}

fn check_home(db: &Db, app: &App) -> Result<()> {
    if group::roster(db)?.and_then(|roster| roster.bots_home).is_some_and(|home| home.0 == app.keys.id) {
        return Ok(());
    }
    refuse!("contact.hand: this machine is not the group's Mochis host")
}

async fn hand(app: &'static App, from: &Member, offer: Offer) -> Result<Answer> {
    let (id, since, has_seat) = (offer.contact.core_id.clone(), offer.contact.added_at, offer.seat.is_some());
    let machine = &from.card.name;
    let (is_held, called) = app.write(|tx| {
        check_home(tx, tx.app)?;
        let Offer { moved, contact, requests, relations, seat, .. } = offer.checked(tx, tx.app, from)?;
        if moved.is_some() {
            refuse!("contact.hand: the merge changed");
        }
        let (url, from_id) = (seat.map(|seat| seat.url), from.card.core_id.clone());
        let mut coming = Coming { from: from_id, at: tx.now, contact, requests, relations, url, dialed: false };
        if let Some(held) = find(tx, &id)? {
            let mut taken: Vec<Taken> = tx.document(TAKEN)?;
            let is_it = |one: &&mut Taken| {
                one.core_id == id && one.from == from.card.core_id && one.admission == since && held.added_at == since
            };
            let Some(one) = taken.iter_mut().find(is_it) else {
                refuse!("contact.hand: this machine is linked to {} itself; {machine} keeps its own link", held.name);
            };
            again(tx, one, coming)?;
            tx.put_document(TAKEN, &taken)?;
            return Ok((true, None));
        }
        let waits = |request: &Kept| request.shown.direction == Direction::Out && request.waits();
        if coming.requests.iter().any(waits) {
            // The answer would come here, where nobody asked.
            let name = &coming.contact.name;
            refuse!("contact.hand: an agent of {machine} waits for an answer of {name}, who comes after that");
        }
        let mut all: Vec<Coming> = tx.document(COMING)?;
        let before = all.iter().find(|one| one.is(&id, from) && one.url == coming.url && one.dialed).is_some();
        all.retain(|one| one.contact.core_id != id && one.is_awaited(tx.now));
        if list(tx)?.len() + all.len() >= MOST {
            let name = &coming.contact.name;
            refuse!("contact.hand: this Mochis host holds {MOST} contacts already; {machine} keeps {name} for now");
        }
        coming.dialed = before;
        all.push(coming.clone());
        tx.put_document(COMING, &all)?;
        Ok((false, before.then_some(coming)))
    })?;
    if let Some(coming) = called {
        // The contact may have followed the call that this machine did not hear the end of.
        tokio::spawn(seat(app, coming, hello::Call::Resume));
    }
    let url = invite::own_url(app, &own(app).await, false)?;
    let internet = funnel::shown(app).map(|funnel| funnel.url);
    let (card, is_linked) = app.read(|view| {
        let known = find(view, &id)?.map(|known| shown(app, view, &known)).transpose()?;
        Ok((card(view, app)?, known.is_some_and(|known| known.link == Link::Connected)))
    })?;
    let signature = app.keys.sign(&follow::signed(&from.card.core_id, &app.keys.id, &id)?);
    Ok(Answer {
        inbox: Some(inbox(app, from, &id, since)),
        card: Some(Place { card, url, internet, proof: Some(1) }),
        signature: Some(signature),
        held: is_held,
        linked: is_held && is_linked,
        seat: (has_seat && !is_held).then(|| "guest".into()),
        ..Answer::default()
    })
}

/// The messages of one contact go to the same place until all of them are here.
fn inbox(app: &App, from: &Member, contact: &str, since: Time) -> String {
    let mut inboxes = app.contacts.inboxes.lock();
    inboxes.retain(|_, inbox| inbox.until > Instant::now());
    let new = || Inbox { id: token::new(), since, until: Instant::now() };
    let inbox = inboxes.entry((from.card.core_id.clone(), contact.into())).or_insert_with(new);
    if inbox.since != since {
        *inbox = new();
    }
    inbox.until = Instant::now() + INBOX;
    inbox.id.clone()
}

/// The machine before says once more what it handed over: something of it may have changed on the way.
fn again(tx: &mut Tx, one: &mut Taken, coming: Coming) -> Result<()> {
    let known = find(tx, &one.core_id)?.ok_or_else(|| Error::Invalid(super::UNKNOWN.into()))?;
    if let Some(mut handed) = coming.relations {
        // Those that are left out ended there meanwhile. One that ended here since stays so.
        let (left, over): (Vec<_>, Vec<_>) =
            mem::take(&mut one.relation_ids).into_iter().partition(|id| handed.iter().any(|touch| touch.id == *id));
        relations::over(tx, &known.core_id, &over)?;
        handed.retain(|touch| !left.contains(&touch.id));
        one.relation_ids = [left, relations::take(tx, &known, handed)?].concat();
    }
    adopt(tx, &known, coming.requests)?;
    let before = mem::replace(&mut one.grants, coming.contact.shown.grants);
    if before == one.grants {
        return Ok(());
    }
    change(tx, &known.core_id, |known| {
        let (as_handed, mut now): (Vec<_>, Vec<_>) =
            mem::take(&mut known.grants).into_iter().partition(|grant| before.contains(grant));
        for grant in &one.grants {
            let is_it = |other: &Grant| (&other.machine, &other.project_id) == (&grant.machine, &grant.project_id);
            // The owner may have closed it here since.
            let is_closed = before.iter().any(is_it) && !as_handed.iter().any(is_it);
            if !is_closed && !now.iter().any(is_it) {
                now.push(grant.clone());
            }
        }
        known.grants = now;
        known.sync_pending += 1;
        Ok(())
    })?;
    reach::shut(tx, &known.core_id, CLOSED)
}

/// This machine calls the contact where the one before did, and is the one that calls it from then on.
async fn dial(app: &'static App, from: &Member, id: String) -> Result<()> {
    let coming = app.write(|tx| {
        check_home(tx, tx.app)?;
        if find(tx, &id)?.is_some() {
            return Ok(None);
        }
        let mut all: Vec<Coming> = tx.document(COMING)?;
        let is_it = |one: &&mut Coming| one.is(&id, from) && one.url.is_some() && one.is_awaited(tx.now);
        let Some(one) = all.iter_mut().find(is_it) else {
            refuse!("contact.hand: {} handed no guest seat for that contact", from.card.name);
        };
        one.dialed = true;
        let one = one.clone();
        tx.put_document(COMING, &all)?;
        Ok(Some(one))
    })?;
    let Some(coming) = coming else { return Ok(()) };
    let (name, url) = (coming.contact.name.clone(), coming.url.clone().unwrap_or_default());
    // It goes on when that takes longer: the contact may have followed by then.
    let called = tokio::spawn(seat(app, coming, hello::Call::Probe));
    let why = match timeout(PROBE, called).await {
        Ok(Ok(None)) => return Ok(()),
        Ok(Ok(Some(why))) => why,
        Ok(Err(_)) | Err(_) => "it took too long".into(),
    };
    refuse!("unreachable: the Mochis host could not dial {name} at {url} ({why})")
}

/// Calls the contact, which follows this machine then. Gives why it did not.
async fn seat(app: &'static App, coming: Coming, how: hello::Call) -> Option<String> {
    let known = coming.known(app);
    if let Err(why) = call::probe(app, &known, how).await {
        return Some(why.into());
    }
    let came = app.write(|tx| arrived(tx, &known.core_id, Some(known.added_at)));
    came.err().map(|error| error.problem().message)
}

/// Who may call here though it is no contact yet: another machine of the group told of it.
pub fn expected(db: &Db, app: &App, id: &str) -> Result<Option<Known>> {
    let coming: Vec<Coming> = db.document(COMING)?;
    let now = Time::now();
    Ok(coming.into_iter().find(|one| one.contact.core_id == id && one.is_awaited(now)).map(|one| one.known(app)))
}

/// It is here: it called, or answered. With `since`, only if it still is the one that was handed over then.
pub fn arrived(tx: &mut Tx, id: &str, since: Option<Time>) -> Result<()> {
    let mut all: Vec<Coming> = tx.document(COMING)?;
    let is_it = |one: &Coming| one.contact.core_id == id && since.is_none_or(|since| one.contact.added_at == since);
    let Some(place) = all.iter().position(is_it) else { return Ok(()) };
    if find(tx, id)?.is_some() {
        return Ok(());
    }
    let coming = all.remove(place);
    tx.put_document(COMING, &all)?;
    let mut known = coming.known(tx.app);
    let mut contacts = list(tx)?;
    known.name = free(&contacts, &known.name);
    contacts.push(known.clone());
    keep(tx, &contacts)?;
    adopt(tx, &known, coming.requests)?;
    let relation_ids = relations::take(tx, &known, coming.relations.unwrap_or_default())?;
    let mut taken: Vec<Taken> = tx.document(TAKEN)?;
    taken.retain(|one| one.core_id != id);
    let grants = known.grants.clone();
    let (core_id, admission) = (known.core_id.clone(), known.added_at);
    taken.push(Taken { core_id, from: coming.from, admission, grants, relation_ids, merged_into: None });
    taken.drain(..taken.len().saturating_sub(TAKEN_KEPT));
    log!(Info, "contacts: {} came here from another machine of the group", known.name);
    tx.put_document(TAKEN, &taken)
}

/// What was asked goes on here. An agent of the other machine that still waits asks again: no answer finds it from here.
fn adopt(tx: &mut Tx, known: &Known, handed: Vec<Kept>) -> Result<()> {
    let mut all = requests::all(tx)?;
    for mut request in handed {
        let is_pending = request.shown.status == Outcome::Pending;
        request.shown.contact.clone_from(&known.name);
        if is_pending && request.shown.direction == Direction::Out {
            (request.shown.status, request.shown.decided_at) = (Outcome::Cancelled, Some(tx.now));
            (request.pending_send, request.pending_cancel) = (false, true);
        }
        match all.iter_mut().find(|kept| kept.shown.id == request.shown.id) {
            Some(kept) if kept.shown.status == Outcome::Pending && !is_pending => *kept = request,
            Some(_) => {}
            None => all.push(request),
        }
    }
    requests::keep(tx, all)?;
    call(tx, &known.core_id)
}

/// The owner removed the contact at the machine that handed it over. It goes here too, however late this comes.
fn cancel(tx: &mut Tx, from: &Member, id: String, admission: Time) -> Result<()> {
    let mut coming: Vec<Coming> = tx.document(COMING)?;
    coming.retain(|one| !(one.is(&id, from) && one.contact.added_at == admission));
    tx.put_document(COMING, &coming)?;
    let mut taken: Vec<Taken> = tx.document(TAKEN)?;
    let is_it = |one: &Taken| one.core_id == id && one.from == from.card.core_id && one.admission == admission;
    let Some(place) = taken.iter().position(is_it) else { return Ok(()) };
    let one = taken.remove(place);
    tx.put_document(TAKEN, &taken)?;
    if one.merged_into.is_none() && find(tx, &id)?.is_some_and(|known| known.added_at == admission) {
        log!(Info, "contacts: {} removed a contact that came from there: it goes here too", from.card.name);
        edit::remove(tx, ContactParams { core_id: id })?;
    }
    Ok(())
}
