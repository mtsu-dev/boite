//! Once a group chose a machine for its mochis, that one speaks for all of it: the contacts of this machine go over to
//! it, with all that is theirs. This one [hands](super::handover) it each contact, and tells the contact to
//! [follow](super::follow). It lets go once the contact is there. One that cannot go stays, and is reached from the
//! whole group as before.

use super::{
    Known, ask, changed, find,
    follow::{Followed, Move},
    keep, list,
    machines::{self, Answer, Hand},
    messages,
    offer::{Batch, Of, Offer, Seat, Since, Touch},
    operations, operator, relations, relay,
    requests::{self, Kept},
};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    group::{self, Member, ask as group_ask},
    store::{Db, Tx},
    words::start,
};
use api::{
    ProjectId, Time,
    contacts::{Grant, Near, Relation, Role},
    projects::Project,
};
use serde::{Deserialize, Serialize};
use std::{mem, time::Duration};
use tokio::time::{Instant, sleep, timeout};

/// Those that were removed here, and the machines that have yet to hear of it: one may have the contact by now.
pub const CALLED_OFF: &str = "contacts:hand-cancels";
/// How long that is told to a machine that does not answer.
const CALLS_OFF: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// When a contact is handed over again after something changed on the way.
const SOON: Duration = Duration::from_secs(1);
/// The same after it failed, at first and at most. The other machine may just not know yet that it is the one.
const AGAIN: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(10 * 60)];
/// The same for a contact that does not reach the other machine: it may be on a network where it never will.
pub const FAR: [Duration; 2] = [Duration::from_secs(10 * 60), Duration::from_secs(6 * 60 * 60)];
/// How a refusal begins that says so.
const UNREACHABLE: &str = "unreachable";

/// How it goes with one contact.
pub struct Try {
    host: String,
    is_under_way: bool,
    wait: Duration,
    next: Instant,
    /// Why the contact does not reach the other machine, for as long as that is so.
    why: Option<String>,
}

/// How long whoever puts the Operator away waits for all of them.
const ALL: Duration = Duration::from_secs(15);

/// A contact that was removed here while it may have been on its way.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalledOff {
    core_id: String,
    admission: Time,
    #[serde(default)]
    name: String,
    at: Time,
    to: Vec<String>,
}

/// All that goes with a contact. What another machine was given holds for as long as this is the same.
#[derive(PartialEq)]
struct Theirs {
    added_at: Time,
    grants: Vec<Grant>,
    requests: Vec<Kept>,
    relations: Vec<Relation>,
}

impl Theirs {
    fn of(db: &Db, known: &Known) -> Result<Self> {
        let id = &known.core_id;
        let (mut requests, mut relations) = (requests::all(db)?, relations::all(db)?);
        requests.retain(|request| request.shown.core_id == *id);
        relations.retain(|one| one.core_id == *id);
        Ok(Self { added_at: known.added_at, grants: known.grants.clone(), requests, relations })
    }
}

/// The machine that speaks for the group, when it is another one.
fn host(db: &Db, app: &App) -> Result<Option<Member>> {
    let home = group::roster(db)?.and_then(|roster| roster.bots_home);
    Ok(home.filter(|home| home.0 != app.keys.id).and_then(|home| group::member(db, &home.0).ok()))
}

/// Whether the other machine may have it: its Boite follows, and it is not of a network that only this one is in.
fn may_go(known: &Known) -> bool {
    !known.lan && can(known, "groupLink")
}

pub fn can(known: &Known, what: &str) -> bool {
    known.capabilities.as_ref().is_some_and(|all| all.contains_key(what))
}

/// Something may have changed: whoever can go now goes.
pub fn settle(app: &'static App) {
    let ready = app.read(|view| {
        let Some(host) = host(view, app)?.filter(|_| super::is_on(view)) else { return Ok(None) };
        if !machines::lets_go(view, &host.card.core_id)? {
            return Ok(None);
        }
        let mut ready = list(view)?;
        ready.retain(may_go);
        Ok(Some((host, ready)))
    });
    let Ok(Some((host, ready))) = ready else { return };
    for known in ready.into_iter().filter(|known| is_turn(app, &host.card.core_id, &known.core_id)) {
        host::task::spawn(go(app, host.clone(), known));
    }
}

/// Hands over whoever can go, now, and waits for that. One that does not reach the other machine is not tried again.
pub async fn all(app: &'static App) {
    let failed = |one: &&mut Try| one.why.is_none();
    app.contacts.hands.lock().values_mut().filter(failed).for_each(|one| one.next = Instant::now());
    settle(app);
    // One that changed on the way goes again at once, and did not fail.
    let is_on_its_way = |one: &Try| one.is_under_way || one.wait.is_zero();
    let over = async {
        loop {
            let ended = app.contacts.handed.notified();
            if !app.contacts.hands.lock().values().any(is_on_its_way) {
                break;
            }
            ended.await;
        }
    };
    drop(timeout(ALL, over).await);
}

/// Whether to begin with a contact. One is handed over once at a time, and waits between two tries.
fn is_turn(app: &App, host: &str, id: &str) -> bool {
    let mut hands = app.contacts.hands.lock();
    if hands.get(id).is_some_and(|one| one.is_under_way || one.host == host && one.next > Instant::now()) {
        return false;
    }
    let before = hands.remove(id).filter(|one| one.host == host);
    let (wait, why) = before.map_or((Duration::ZERO, None), |one| (one.wait, one.why));
    hands.insert(id.into(), Try { host: host.into(), is_under_way: true, wait, next: Instant::now(), why });
    true
}

/// Why a contact is not at the machine that speaks for the group, when it cannot reach that one.
pub fn why(db: &Db, app: &App, id: &str) -> Result<Option<String>> {
    let home = group::roster(db)?.and_then(|roster| roster.bots_home);
    let hands = app.contacts.hands.lock();
    let here = hands.get(id).filter(|one| home.is_some_and(|home| home.0 == one.host));
    Ok(here.and_then(|one| one.why.clone()))
}

async fn go(app: &'static App, host: Member, known: Known) {
    let again = attempt(app, &host, &known).await;
    app.contacts.handed.notify_waiters();
    if let Some(wait) = again {
        sleep(wait).await;
        settle(app);
    }
}

/// Hands one over. Gives when to do so again, if it stayed.
async fn attempt(app: &'static App, host: &Member, known: &Known) -> Option<Duration> {
    let went = hand(app, host, known).await;
    let (wait, is_news) = {
        let mut hands = app.contacts.hands.lock();
        if matches!(went, Ok(true)) {
            hands.remove(&known.core_id);
        }
        // Without a place it is gone, or its owner removed it.
        let one = hands.get_mut(&known.core_id)?;
        let (mut wait, mut far) = (SOON, None);
        if let Err(error) = went {
            let why = error.problem().message;
            log!(Info, "contacts: {} stays here for now: {why}", known.name);
            far = why.strip_prefix(UNREACHABLE).map(|why| stays(known, why));
            let [first, longest] = if far.is_some() { FAR } else { AGAIN };
            one.wait = (one.wait * 2).clamp(first, longest);
            wait = one.wait;
        }
        (one.is_under_way, one.next) = (false, Instant::now() + wait);
        (wait, mem::replace(&mut one.why, far) != one.why)
    };
    if is_news {
        // The others read it beside the contact.
        let told = app.write(|tx| {
            changed(tx);
            Ok(())
        });
        told.unwrap_or_else(|error| log!("contacts: the machines of the group did not hear of a contact: {error:?}"));
    }
    Some(wait)
}

/// What the others read of one that does not reach the machine, for the reason that it gave.
fn stays(known: &Known, why: &str) -> String {
    let name = &known.name;
    let older = if known.role == Role::Guest && !can(known, "guestSeat") {
        format!(
            ": {name} runs an older Boite, which must dial the Mochis host itself; once it updates, the Mochis host \
             dials it instead. {}",
            why.trim_start_matches(": ")
        )
    } else {
        why.into()
    };
    start(&format!("{UNREACHABLE}{older}"), 300)
}

async fn ask_host(app: &'static App, host: &Member, asked: Hand) -> Result<Answer> {
    group_ask::ask::<group_ask::ContactHand>(app, host, &asked).await
}

/// Hands one over. It does not go when something of it changed meanwhile.
async fn hand(app: &'static App, host: &Member, known: &Known) -> Result<bool> {
    let id = &known.core_id;
    let (before, offer) = app.read(|view| {
        let now = find(view, id)?.ok_or_else(|| Error::Invalid(super::UNKNOWN.into()))?;
        Ok((Theirs::of(view, &now)?, offer(view, app, now)?))
    })?;
    let mut answer = ask_host(app, host, Hand::Contact(Box::new(offer.clone()))).await?;
    // It is there by now, if only the last answer was lost.
    if !(answer.held && (answer.linked || answer.merge_id.is_some())) {
        follows(app, host, known, &offer, &mut answer).await?;
    }
    let messages = app.write(|tx| {
        operator::part(tx, known)?;
        messages::part(tx, id)
    })?;
    let mut after = 0;
    loop {
        let (next, last) = app.read(|view| messages::batch(view, id, after))?;
        if next.is_empty() {
            break;
        }
        let Some(inbox) = answer.inbox.clone() else {
            refuse!("contact.hand: update the Mochis host before moving private messages");
        };
        ask_host(app, host, Hand::Messages(Batch { contact: id.clone(), inbox, messages: next })).await?;
        after = last;
    }
    app.write(|tx| release(tx, host, id, &before, &messages))
}

/// The contact goes to the other machine, or lets it call.
async fn follows(app: &'static App, host: &Member, known: &Known, offer: &Offer, answer: &mut Answer) -> Result<()> {
    let name = &known.name;
    let (Some(card), Some(signature)) = (answer.card.take(), answer.signature.take()) else {
        refuse!("contact.hand: expected the card of the Mochis host and its signature");
    };
    if card.card.core_id != host.card.core_id {
        refuse!("contact.hand: expected the card of the Mochis host");
    }
    let seat = answer.seat.take().filter(|_| offer.seat.is_some());
    let asked =
        Move { card: Some(card), signature: Some(signature), merge_id: answer.merge_id.clone(), seat, check: None };
    let Followed { ok, seat, .. } = ask::ask::<operations::Move>(app, known, &asked).await?;
    if !ok {
        refuse!("contact.move: {name} did not follow");
    }
    if let Some(merge) = answer.merge_id.clone().filter(|_| !answer.held) {
        // It had both already. The other machine takes what is here once it hears that the contact knows.
        let offer = Offer { moved: Some(merge), ..offer.clone() };
        *answer = ask_host(app, host, Hand::Contact(Box::new(offer))).await?;
        if !answer.held {
            refuse!("contact.hand: the merge changed");
        }
    } else if asked.seat.is_some() && seat.is_some() {
        ask_host(app, host, Hand::Dial(Of { contact: known.core_id.clone() })).await?;
    }
    Ok(())
}

/// A contact as the other machine is to have it. What is open to it here is with this machine from there.
fn offer(db: &Db, app: &App, mut known: Known) -> Result<Offer> {
    for grant in known.grants.iter_mut().filter(|grant| grant.machine.is_none()) {
        let project = grant.project_id.parse().ok().map(|id: ProjectId| db.find::<Project>(id)).transpose()?.flatten();
        let name = project.map_or_else(|| grant.project_id.clone(), |project| start(&project.name, 200));
        (grant.machine, grant.name) = (Some(app.keys.id.clone()), Some(name));
    }
    let Theirs { requests, relations, .. } = Theirs::of(db, &known)?;
    let mut handed = vec![];
    for Relation { id, local, remote, request_id, .. } in relations {
        let Some((member, thread_id)) = relay::owner(db, app, &local.thread_id)? else {
            log!("contacts: a relation with {} stays behind: its machine left the group", known.name);
            continue;
        };
        handed.push(Touch { id, member: Some(member), local: Near { thread_id, ..local }, remote, request_id });
    }
    // Whoever this machine calls may be where the other finds it only by the same address.
    let url = known.url.take().filter(|_| known.role == Role::Guest && can(&known, "guestSeat"));
    let seat = url.map(|url| Seat { url });
    Ok(Offer { prepare: true, moved: None, contact: known, requests, relations: Some(handed), seat })
}

/// The contact is at the other machine: this one keeps what its conversations asked, and lets the rest go.
fn release(tx: &mut Tx, host: &Member, id: &str, before: &Theirs, messages: &str) -> Result<bool> {
    let Some(known) = find(tx, id)? else { return Ok(true) };
    if Theirs::of(tx, &known)? != *before || messages::all_stand(tx, id)? != messages {
        return Ok(false);
    }
    let mut contacts = list(tx)?;
    contacts.retain(|known| known.core_id != id);
    keep(tx, &contacts)?;
    messages::forget(tx, id)?;
    relations::hand_over(tx, id)?;
    machines::part(tx, id)?;
    log!(Info, "contacts: {} is reached at {} from now on", known.name, host.card.name);
    group::call(tx, &host.card.core_id)?;
    // Without contacts, the Operator of this machine may have nothing more to do here.
    machines::look(tx)?;
    Ok(true)
}

/// The owner removed a contact. A machine that has it from here, or is about to, hears of that.
pub fn removed(tx: &mut Tx, known: &Known) -> Result<()> {
    tx.app.contacts.hands.lock().remove(&known.core_id);
    let to: Vec<String> = group::others(tx, tx.app)?.into_iter().map(|member| member.card.core_id).collect();
    if to.is_empty() || !can(known, "groupLink") {
        return Ok(());
    }
    let (core_id, admission, at) = (known.core_id.clone(), known.added_at, tx.now);
    let mut all: Vec<CalledOff> = tx.document(CALLED_OFF)?;
    all.retain(|one| one.at + CALLS_OFF > at && (&one.core_id, one.admission) != (&core_id, admission));
    all.push(CalledOff { core_id, admission, name: known.name.clone(), at, to: to.clone() });
    tx.put_document(CALLED_OFF, &all)?;
    to.iter().try_for_each(|machine| group::call(tx, machine))
}

/// Tells another machine of those.
pub async fn call_off(app: &'static App, machine: &Member) -> Result<()> {
    let id = &machine.card.core_id;
    let mut all: Vec<CalledOff> = app.read(|view| view.document(CALLED_OFF))?;
    all.retain(|one| one.at + CALLS_OFF > Time::now() && one.to.contains(id));
    for CalledOff { core_id, admission, .. } in all {
        let asked = Hand::Cancel(Since { contact: core_id.clone(), admission });
        match ask_host(app, machine, asked).await {
            // One that does not take that has no contact from here.
            Ok(_) | Err(Error::Refused(_)) => {}
            Err(error) => return Err(error),
        }
        app.write(|tx| {
            let mut all: Vec<CalledOff> = tx.document(CALLED_OFF)?;
            let it = all.iter_mut().filter(|one| (&one.core_id, one.admission) == (&core_id, admission));
            it.for_each(|one| one.to.retain(|to| to != id));
            all.retain(|one| !one.to.is_empty());
            tx.put_document(CALLED_OFF, &all)
        })?;
    }
    Ok(())
}
