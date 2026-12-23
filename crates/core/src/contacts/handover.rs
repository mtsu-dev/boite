//! The machine that a group chose for its mochis speaks for all of it, and the contacts of the others come over to it.
//! The one that is linked to a contact [hands](super::handing) it over, and this machine signs that the contact is to
//! [follow](super::follow) it. The contact is one of this machine once the two spoke with each other: until then it
//! stays with the other, and nothing changes for anybody.

use super::{
    Known, MOST, call, card, find, fingerprint,
    follow::{self, Place},
    free, funnel, hello, invite, keep, list, messages,
    offer::{Answer, Asked, Batch, Of, Offer, Since, Touch},
    own, relations,
    requests::{self, Kept},
    shown,
    taken::{self, Taken},
};
use crate::{
    App,
    error::{Result, log, refuse},
    group::{self, Member},
    store::{Db, Tx},
    token,
};
use api::{
    Time,
    contacts::{Direction, Link, Outcome, Role},
};
use serde::{Deserialize, Serialize};
use std::{mem, time::Duration};
use tokio::time::{Instant, timeout};

/// Those that are on their way here.
pub const COMING: &str = "contacts:incoming";
/// How long one has to come, unless this machine called it already.
const PATIENCE: Duration = Duration::from_secs(60 * 60);
/// How long this machine tries to reach one. The machine that asks for it waits a little longer.
pub const PROBE: Duration = Duration::from_millis(3500);
/// How long the messages of the owners may take to come after the contact, each time.
const INBOX: Duration = Duration::from_secs(5 * 60);

/// One that is on its way.
#[derive(Clone, Serialize, Deserialize)]
pub struct Coming {
    pub from: String,
    at: Time,
    pub contact: Known,
    pub requests: Vec<Kept>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub relations: Option<Vec<Touch>>,
    /// This machine is to call it there.
    #[serde(default, skip_serializing_if = "api::none")]
    url: Option<String>,
    /// It did, so the contact may have followed.
    #[serde(default, skip_serializing_if = "api::is_false")]
    dialed: bool,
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

    /// An answer that an agent of the machine before waits for would come here, where nobody asked.
    pub fn check_answers(&self, machine: &str) -> Result<()> {
        let waits = |request: &Kept| request.shown.direction == Direction::Out && request.waits();
        if self.requests.iter().any(waits) {
            let name = &self.contact.name;
            refuse!("contact.hand: an agent of {machine} waits for an answer of {name}, who comes after that");
        }
        Ok(())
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
        Asked::Cancel(Since { contact, admission }) => app.write(|tx| cancel(tx, &from, &contact, admission))?,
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
    let (id, has_seat, machine) = (offer.contact.core_id.clone(), offer.seat.is_some(), &from.card.name);
    // The first versions hand each over once, and let go right away.
    let is_confirmed = !offer.prepare || taken::is_confirmed(app, from, &offer).await?;
    let (here, since, called) = app.write(|tx| {
        check_home(tx, tx.app)?;
        let Offer { moved, contact, requests, relations, seat, .. } = offer.checked(tx, tx.app, from)?;
        let (url, from_id) = (seat.map(|seat| seat.url), from.card.core_id.clone());
        let mut coming = Coming { from: from_id, at: tx.now, contact, requests, relations, url, dialed: false };
        if let Some(held) = find(tx, &id)? {
            let here = taken::take(tx, &held, from, coming, moved.as_deref(), is_confirmed)?;
            return Ok((Some(here), held.added_at, None));
        }
        if moved.is_some() {
            refuse!("contact.hand: the merge changed");
        }
        coming.check_answers(machine)?;
        let mut all: Vec<Coming> = tx.document(COMING)?;
        coming.dialed = all.iter().any(|one| one.is(&id, from) && one.url == coming.url && one.dialed);
        all.retain(|one| one.contact.core_id != id && one.is_awaited(tx.now));
        if list(tx)?.len() + all.len() >= MOST {
            let name = &coming.contact.name;
            refuse!("contact.hand: this Mochis host holds {MOST} contacts already; {machine} keeps {name} for now");
        }
        all.push(coming.clone());
        tx.put_document(COMING, &all)?;
        Ok((None, coming.contact.added_at, coming.dialed.then_some(coming)))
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
    let is_held = here.as_ref().is_some_and(|here| here.is_held);
    Ok(Answer {
        inbox: Some(inbox(app, from, &id, since)),
        card: Some(Place { card, url, internet, proof: Some(1) }),
        signature: Some(signature),
        held: is_held,
        linked: is_held && is_linked,
        seat: (has_seat && here.is_none()).then(|| "guest".into()),
        merge_id: here.and_then(|here| here.merge),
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
    let mut coming = all.remove(place);
    tx.put_document(COMING, &all)?;
    let mut known = coming.known(tx.app);
    let mut contacts = list(tx)?;
    known.name = free(&contacts, &known.name);
    contacts.push(known.clone());
    keep(tx, &contacts)?;
    adopt(tx, &known, mem::take(&mut coming.requests))?;
    let relation_ids = relations::take(tx, &known, coming.relations.take().unwrap_or_default())?;
    log!(Info, "contacts: {} came here from another machine of the group", known.name);
    taken::note(tx, Taken::new(&coming, relation_ids))
}

/// What was asked goes on here. An agent of the other machine that still waits asks again: no answer finds it from here.
pub fn adopt(tx: &mut Tx, known: &Known, handed: Vec<Kept>) -> Result<()> {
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

/// The owner removed the contact at the machine that handed it over, however late this comes.
fn cancel(tx: &mut Tx, from: &Member, id: &str, admission: Time) -> Result<()> {
    let mut coming: Vec<Coming> = tx.document(COMING)?;
    coming.retain(|one| !(one.is(id, from) && one.contact.added_at == admission));
    tx.put_document(COMING, &coming)?;
    taken::take_back(tx, from, id, admission)
}
