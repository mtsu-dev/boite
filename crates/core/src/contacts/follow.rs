//! A contact that is several machines speaks through one of them, and may change which. The one it goes to signs that,
//! and this machine follows once it answers there itself. Whatever this one had of the contact is of the new machine
//! then, and a conversation of the one before keeps [its name](super::relay::alias) there.

use super::{
    Card, Known, barred, find, flags, held,
    hello::Call,
    invite, keep, link, list, mailboxes, messages, reach, relations, relay,
    requests::{self, Kept},
    tell,
};
use crate::{
    App,
    contacts::{call, fingerprint},
    error::{Error, Result, log, refuse},
    group::links,
    keys, letters,
    store::{Db, Tx},
};
use api::{
    Time,
    contacts::{Contact, Direction, Role},
    letters::{Correspondent, End},
};
use futures_util::future::select_ok;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout};

/// What the new machine signs, with the three that it is about.
const SAYS_MOVE: &str = "boite-contact-move\n";
/// The moves that led to a contact which this machine had already: whoever moved may not have heard that it did.
pub const RECEIPTS: &str = "contacts:move-receipts";
const RECEIPTS_KEPT: usize = 256;
/// How long the new machine has to answer. The one that asks for the move waits a little longer.
const PROBE: Duration = Duration::from_millis(3500);
/// How long the new machine has to call here, when it is the one that calls.
const SEAT: Duration = Duration::from_secs(10 * 60);
/// How long the way to the machine before stays, for it to hear that this one follows.
const FAREWELL: Duration = Duration::from_secs(2);

/// Where a contact goes.
#[derive(Clone, Serialize, Deserialize)]
pub struct Place {
    #[serde(flatten)]
    pub card: Card,
    pub url: String,
    #[serde(default, skip_serializing_if = "api::none")]
    pub internet: Option<String>,
    /// It signs the hello of whoever only asks who answers there.
    #[serde(default, skip_serializing_if = "api::none")]
    pub proof: Option<u8>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    #[serde(default, skip_serializing_if = "api::none")]
    pub card: Option<Place>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub signature: Option<String>,
    /// Its name, when the new machine knew this one before.
    #[serde(default, skip_serializing_if = "api::none")]
    pub merge_id: Option<String>,
    /// `guest` when the new machine calls, as the one before did.
    #[serde(default, skip_serializing_if = "api::none")]
    pub seat: Option<String>,
    /// Only asks whether the move of that name was made.
    #[serde(default, skip_serializing_if = "api::none")]
    pub check: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Followed {
    #[serde(default)]
    pub ok: bool,
    #[serde(default, skip_serializing_if = "api::none")]
    pub seat: Option<String>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub confirmed: Option<bool>,
}

/// A machine that may call here from now on, in the place of a contact that did.
pub struct Seat {
    from: String,
    /// Since when that one is a contact.
    admission: Time,
    card: Card,
    until: Instant,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    id: String,
    core_id: String,
    added_at: Time,
}

/// The words that the machine `to` signs, to take `contact` over from the machine `from`.
pub fn signed(from: &str, to: &str, contact: &str) -> Result<String> {
    Ok(format!("{SAYS_MOVE}{}", serde_json::to_string(&(from, to, contact))?))
}

/// A contact says that it is reached at another machine of its owner from now on.
pub async fn moved(app: &'static App, from: Known, asked: Move) -> Result<Followed> {
    let done = Followed { ok: true, ..Followed::default() };
    if let Some(id) = asked.check {
        let is_it = |one: &Receipt| (&one.id, &one.core_id, one.added_at) == (&id, &from.core_id, from.added_at);
        let is_known = app.read(|view| Ok(view.document::<Vec<Receipt>>(RECEIPTS)?.iter().any(is_it)))?;
        return Ok(Followed { confirmed: Some(is_known), ..done });
    }
    let (Some(Place { card, url, internet, .. }), Some(signature)) = (asked.card, asked.signature) else {
        return Err(Error::Invalid("move.card: expected the card of the new core and its signature".into()));
    };
    let card = invite::checked(card, "move.card")?;
    let mut roads = vec![invite::origin(&url, "move.card.url")?];
    let internet = internet.map(|url| invite::origin(&url, "move.card.internet")).transpose()?;
    roads.extend(internet.filter(|url| *url != roads[0]));
    if !keys::vouched(&card.public_key, &signed(&from.core_id, &card.core_id, &app.keys.id)?, &signature) {
        refuse!("move.signature: expected the new core's key to sign this move");
    }
    let id = card.core_id.clone();
    let (is_ours, is_known) = app.read(|view| Ok((links::machine(view, &id).is_ok(), find(view, &id)?.is_some())))?;
    if is_ours || id == app.keys.id {
        refuse!("move.card: that core is one of your machines");
    }
    if id == from.core_id {
        return Ok(done);
    }
    if !is_known && from.role == Role::Host && asked.seat.as_deref() == Some("guest") {
        let seat = Seat { from: from.core_id.clone(), admission: from.added_at, card, until: Instant::now() + SEAT };
        app.contacts.seats.lock().insert(id, seat);
        return Ok(Followed { seat: asked.seat, ..done });
    }
    let road = if is_known { None } else { Some(answers_at(app, &card, roads).await?) };
    app.write(|tx| {
        let old = find(tx, &from.core_id)?.filter(|old| old.added_at == from.added_at);
        let Some(old) = old else { refuse!("contact.move: removed meanwhile") };
        follow(tx, old, card, road)?;
        let (Some(id), Some(now)) = (asked.merge_id, find(tx, &id)?) else { return Ok(()) };
        let mut receipts: Vec<Receipt> = tx.document(RECEIPTS)?;
        receipts.push(Receipt { id, core_id: now.core_id.clone(), added_at: now.added_at });
        receipts.drain(..receipts.len().saturating_sub(RECEIPTS_KEPT));
        tx.put_document(RECEIPTS, &receipts)
    })?;
    Ok(done)
}

/// The first of some addresses where the new machine itself answers.
async fn answers_at(app: &'static App, card: &Card, roads: Vec<String>) -> Result<String> {
    let tries = roads.iter().map(|url| {
        let there = there(card, Role::Guest, Some(url.clone()));
        Box::pin(async move { call::probe(app, &there, Call::Probe).await.map(|()| url.clone()) })
    });
    let away = |why: &str| {
        let roads = roads.join(" or ");
        Error::Refused(format!("unreachable: {} at {roads} did not answer ({why})", card.machine))
    };
    match timeout(PROBE, select_ok(tries)).await {
        Ok(Ok((url, _))) => Ok(url),
        Ok(Err(why)) => Err(away(why)),
        Err(_) => Err(away("it took too long")),
    }
}

/// The new machine, as a contact that nothing is known of yet.
fn there(card: &Card, role: Role, url: Option<String>) -> Known {
    let shown = Contact {
        core_id: card.core_id.clone(),
        name: card.machine.clone(),
        machine: card.machine.clone(),
        role,
        url,
        ..Contact::default()
    };
    let (public_key, sealed) = (card.public_key.clone(), card.sealed.clone());
    Known { shown, public_key, sealed, sync_pending: 0, announced: None, through: None, joined: vec![] }
}

impl Seat {
    /// The contact whose place it is, for as long as that one is what it was.
    fn holder(&self, db: &Db) -> Result<Option<Known>> {
        let old = find(db, &self.from)?.filter(|_| self.until > Instant::now());
        Ok(old.filter(|old| old.added_at == self.admission))
    }
}

/// Who may call here as the machine that a contact moves to.
pub fn seat(app: &App, db: &Db, id: &str) -> Result<Option<Known>> {
    let seats = app.contacts.seats.lock();
    let Some(seat) = seats.get(id) else { return Ok(None) };
    Ok(seat.holder(db)?.map(|_| there(&seat.card, Role::Host, None)))
}

/// It called: this machine follows.
pub fn seated(tx: &mut Tx, id: &str) -> Result<()> {
    let Some(seat) = tx.app.contacts.seats.lock().remove(id) else { return Ok(()) };
    match seat.holder(tx)? {
        Some(old) if find(tx, id)?.is_none() => follow(tx, old, seat.card, None),
        _ => Ok(()),
    }
}

/// From one machine of a contact to another.
pub struct Way<'a> {
    pub from: &'a str,
    pub to: &'a str,
    /// What the contact is called here.
    pub name: &'a str,
}

impl Way<'_> {
    /// The name that a conversation has at the new machine: its own ones lose what told them apart.
    pub fn thread(&self, thread: &End) -> Result<End> {
        match thread.as_str().split_once(relay::MARK) {
            Some((id, machine)) if self.to.starts_with(machine) => id.parse().map_err(Error::Invalid),
            Some(_) => Ok(thread.clone()),
            None => relay::alias(self.from, thread),
        }
    }

    pub fn correspondent(&self, there: &mut Correspondent) -> Result<()> {
        if there.core_id == self.from {
            there.thread_id = self.thread(&there.thread_id)?;
            (there.core_id, there.machine) = (self.to.into(), self.name.into());
        }
        Ok(())
    }
}

/// Whatever is of the contact `old` is of that machine from now on. Without a `road`, it calls here, or did before.
fn follow(tx: &mut Tx, old: Known, card: Card, road: Option<String>) -> Result<()> {
    let (from, to) = (old.core_id.clone(), card.core_id.clone());
    let mut all = list(tx)?;
    let known = all.iter().find(|known| known.core_id == to).map(|known| known.name.clone());
    let is_known = known.is_some();
    let name = known.unwrap_or_else(|| if old.name == old.machine { &card.machine } else { &old.name }.clone());
    if is_known {
        all.retain(|known| known.core_id != from);
    } else {
        let role = if road.is_some() { Role::Guest } else { Role::Host };
        let there = there(&card, role, road);
        let shown = Contact {
            core_id: to.clone(),
            name: name.clone(),
            // Several machines are behind it from now on, even before it says so.
            group: Some(card.machine.clone()),
            fingerprint: fingerprint::fingerprint([&tx.app.keys.public, &card.public_key]),
            grants: old.grants.clone(),
            offers: old.offers.clone(),
            trusted: old.trusted,
            added_at: old.added_at,
            last_seen_at: old.last_seen_at,
            capabilities: old.capabilities.clone(),
            bot: old.bot.clone(),
            ..there.shown.clone()
        };
        let there = Known { shown, sync_pending: old.sync_pending + 1, ..there };
        all.iter_mut().filter(|known| known.core_id == from).for_each(|known| known.clone_from(&there));
    }
    log!(Info, "contacts: {name} is reached at another of its machines now, {}", card.machine);
    let left = from.clone();
    tx.then(move |app| leave(app, left));
    let way = Way { from: &from, to: &to, name: &name };
    mailboxes::follow(tx, &way)?;
    keep(tx, &all)?;
    follow_requests(tx, &way)?;
    messages::follow(tx, &way)?;
    relations::follow(tx, &way)?;
    flags::follow(tx, &way)?;
    reach::follow(tx, &way)?;
    barred::follow(tx, &way)?;
    held::follow(tx, &way)?;
    follow_letters(tx, &way, &old.name)?;
    tx.then(move |app| tell::news(app, &to));
    Ok(())
}

fn follow_requests(tx: &mut Tx, way: &Way) -> Result<()> {
    let mut requests = requests::all(tx)?;
    for Kept { shown: request, .. } in requests.iter_mut().filter(|request| request.shown.core_id == way.from) {
        (request.core_id, request.contact) = (way.to.into(), way.name.into());
        way.correspondent(&mut request.from)?;
        if let Some(target) = request.target.as_mut().filter(|_| request.direction == Direction::Out) {
            target.thread_id = way.thread(&target.thread_id)?;
        }
        if let Some(relation) = &mut request.relation {
            (relation.core_id, relation.contact) = (way.to.into(), way.name.into());
            way.correspondent(&mut relation.remote)?;
        }
    }
    requests::keep(tx, requests)
}

fn follow_letters(tx: &mut Tx, way: &Way, old_name: &str) -> Result<()> {
    let of = "WHERE data ->> '$.to.coreId' = ?1 OR data ->> '$.from.coreId' = ?1 OR data ->> '$.contact.coreId' = ?1";
    for mut letter in letters::all(tx, of, [way.from])? {
        way.correspondent(&mut letter.from)?;
        if letter.to.core_id == way.from {
            (letter.to.core_id, letter.to.thread_id) = (way.to.into(), way.thread(&letter.to.thread_id)?);
            if letter.to_machine == old_name {
                letter.to_machine = way.name.into();
            }
        }
        if let Some(contact) = letter.contact.as_mut().filter(|contact| contact.core_id == way.from) {
            (contact.core_id, contact.name) = (way.to.into(), way.name.into());
        }
        letters::take_over(tx, &letter)?;
        letters::stirred(tx, &letter);
    }
    Ok(())
}

/// The machine before hears on its own link that this one follows, and then the link ends.
fn leave(app: &'static App, id: String) {
    app.contacts.peers.lock().entry(id.clone()).or_default().leaves = true;
    host::task::spawn(async move {
        sleep(FAREWELL).await;
        if let Some(peer) = app.contacts.peers.lock().get_mut(&id) {
            peer.leaves = false;
        }
        link::settle(app);
    });
}
