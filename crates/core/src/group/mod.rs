//! The machines of one owner as one: each lets in the devices of all, and asks the others for what they have.
//!
//! There is no server. Every machine keeps the same [list](roster), changes it in its own name and tells the others,
//! who add what they know. Whatever one wants of another is an [operation](ask) that it asks for, signed and sealed.
//! Something that waits for a machine that is off waits in the journal, and a [timer](Timer::Visit) tries again. A
//! machine whose group agrees asks nobody anything.
//!
//! A machine comes in with an [invitation](join). A client goes [from one to another](clients) with its own key or a
//! ticket, or [through](relay) one that reaches the other.
//!
//! Two machines that are in no group are [linked](links) by hand, for their agents alone.

pub mod ask;
mod begin;
mod bridge;
mod clients;
mod former;
mod join;
pub mod links;
mod merge;
mod notify;
mod operations;
pub mod quota;
pub mod readers;
mod roster;
pub mod seal;
mod tickets;
mod view;
mod visits;

pub use ask::{ROUTE as ASK, first, hear};
pub use begin::standing;
pub use clients::{admit, end, refuse_removed, sign_in};
pub use former::{follow, take_over};
pub use join::{ROUTE as JOIN, unknown, welcome};
pub use notify::{away, forward, notified_by, subscribed};
pub use roster::{Member, Roster};
pub use tickets::enter;
pub use visits::{call, has_answered, is_away, soon, visit};

use crate::{
    App, Caller, builds, contacts, devices,
    error::{Error, Result, log, refuse},
    keys,
    mochis::afar,
    order,
    router::{Ctx, Routes},
    server,
    settings::settings,
    store::{Db, Tx, View},
    talk::mail,
    team::far,
    timers::{self, Timer},
};
use api::{
    DONE, Done, Time,
    group::{
        Create, Get, Group, HomeParams, Invite, Join, Leave, MachineParams, NameParams, Presence, Remove, Rename,
        SetBotsHome, SetSettingsHome, Updated,
    },
    rules::{Items, MachineId, Origin},
};
use begin::{Entering, begin, create, ensure};
use bridge::Carriers;
use futures_util::future::join_all;
use parking_lot::Mutex;
use quota::{Asker, Quota};
use roster::{Admission, Card, Served};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    sync::atomic::AtomicUsize,
    time::Duration,
};
use tokio::{sync::watch, time::timeout};
use view::{for_owner, shown};
pub use visits::Peer;

const DOCUMENT: &str = "group";
/// When each machine last said something.
const SEEN: &str = "group.seen";
/// How long a machine that leaves waits for the others to hear of it.
const FAREWELL: Duration = Duration::from_secs(6);

/// What is known of the group only while the core runs.
#[derive(Default)]
pub struct Live {
    pub peers: Mutex<HashMap<String, Peer>>,
    /// What each machine and each contact asked for lately. Whoever leaves the group stays in it: what they said could
    /// still be said again.
    askers: Mutex<HashMap<String, Asker>>,
    invited: Mutex<HashMap<String, join::Invited>>,
    /// How many machines came with an invitation.
    came: Mutex<Quota>,
    /// How many are taking this machine into a group.
    entering: AtomicUsize,
    carriers: Carriers,
    /// Rung when a machine or a device may have been let in or sent away.
    changed: watch::Sender<()>,
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(|view, _| {
        let device = devices::own(view, view.caller).ok().and_then(|paired| paired.device().map(str::to_string));
        roster(view)?.map(|roster| shown(view, &roster, device)).transpose()
    });
    routes.call::<Create, _>(|ctx, NameParams { name }| {
        begin(ctx, move |tx| {
            let name = group_name(&name)?;
            if let Some(Roster { name, .. }) = roster(tx)? {
                refuse!(
                    { "says": "group-start", "name": name },
                    "This machine already belongs to the group {name}. Leave it before starting another."
                );
            }
            let roster = create(tx, name)?;
            for_owner(tx, &roster)
        })
    });
    routes.write::<Rename>(|tx, NameParams { name }| {
        let name = group_name(&name)?;
        let roster = change(tx, |_, roster, _| {
            if roster.name != name {
                roster.name = name;
                roster.name_rev = Some(roster.name_rev.unwrap_or_default() + 1);
            }
            Ok(())
        })?;
        for_owner(tx, &roster)
    });
    routes.write::<Remove>(remove);
    routes.write::<SetSettingsHome>(|tx, HomeParams { core_id }| {
        entrust(tx, core_id, |roster| (&mut roster.settings_home, &mut roster.settings_home_rev))
    });
    routes.write::<SetBotsHome>(|tx, HomeParams { core_id }| {
        entrust(tx, core_id, |roster| (&mut roster.bots_home, &mut roster.bots_home_rev))
    });
    routes.call::<Leave, _>(leave);
    routes.write::<Invite>(|tx, _| join::invite(tx));
    routes.call::<Join, _>(join::enter);
    clients::routes(routes);
    links::routes(routes);
}

/// The list, if this machine is in a group.
pub fn roster(db: &Db) -> Result<Option<Roster>> {
    db.document(DOCUMENT)
}

/// Refuses a group in the place of one that nobody can read: all the devices of that one would be sent away.
fn refuse_lost(db: &Db) -> Result<()> {
    let Some(file) = db.lost(DOCUMENT) else { return Ok(()) };
    refuse!(
        { "says": "group-unreadable", "file": file },
        "The list of the machines and devices of your group cannot be read any more. It is kept in {}. Move that file to another folder to begin a new group, then add your machines and devices again.",
        file.display()
    )
}

fn required(db: &Db) -> Result<Roster> {
    if let Some(roster) = roster(db)? {
        return Ok(roster);
    }
    refuse_lost(db)?;
    Err(Error::Refused("This machine belongs to no group.".into()))
}

/// A machine that is in the group.
pub fn member(db: &Db, id: &str) -> Result<Member> {
    let member = roster(db)?.and_then(|roster| roster.member(id).cloned());
    let not_in = || Error::Because(format!("{id} is not a machine of this group."), json!({ "field": "coreId" }));
    member.ok_or_else(not_in)
}

/// The other machines of the group.
pub fn others(db: &Db, app: &App) -> Result<Vec<Member>> {
    let roster = roster(db)?;
    let members = roster.iter().flat_map(Roster::members).filter(|member| member.card.core_id != app.keys.id);
    Ok(members.cloned().collect())
}

/// The name of this machine.
pub fn own_name() -> String {
    roster::named(&server::machine_name(), 100, "Boite")
}

fn group_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.encode_utf16().count() > 80 {
        return Err(Error::Invalid("name: expected 1 to 80 characters".into()));
    }
    Ok(name.into())
}

/// Changes the list in the name of this machine. `change` is told the count of what it writes.
fn change(tx: &mut Tx, change: impl FnOnce(&Tx, &mut Roster, u64) -> Result<()>) -> Result<Roster> {
    keys::check()?;
    let before = required(tx)?;
    let mut roster = before.clone();
    change(tx, &mut roster, before.next())?;
    if roster != before {
        keep(tx, Some(&roster))?;
    }
    Ok(roster)
}

/// Writes the list down. Whoever it does not let in any more goes, and every other machine is to hear of it.
fn keep(tx: &mut Tx, roster: Option<&Roster>) -> Result<()> {
    let app = tx.app;
    let face = contacts::face(tx)?;
    tx.put_document(DOCUMENT, &roster)?;
    if let Some(roster) = roster {
        links::end_with(tx, roster)?;
    }
    if contacts::face(tx)? != face {
        contacts::tell_all(tx)?;
    }
    clients::settle(tx, roster)?;
    mail::settle(tx)?;
    contacts::copies::settle(tx)?;
    far::settle(tx)?;
    afar::settle(tx)?;
    builds::settle(tx)?;
    tx.execute("DELETE FROM timers WHERE what LIKE '{\"Visit\":%'", [])?;
    for other in links::machines(tx, app)? {
        timers::set(tx, &Timer::Visit(other.card.core_id), tx.now)?;
    }
    contacts::machines::settle(tx)?;
    if roster.is_none() {
        tx.put_document(SEEN, &BTreeMap::<String, Time>::new())?;
    }
    let is_over = roster.is_none();
    tx.then(move |app| {
        let mut peers = app.group.peers.lock();
        peers.values_mut().for_each(|peer| peer.missed = 0);
        if is_over {
            peers.clear();
            app.group.invited.lock().clear();
        }
        drop(peers);
        stir(app);
        bridge::settle(app);
        // A group is reached through the tailnet, which is open for nothing else.
        app.reach.asked.notify_one();
    });
    tx.emit(&Updated {});
    Ok(())
}

/// What this machine says of itself.
fn card(db: &Db, app: &App) -> Result<Card> {
    let (keys, name) = (&app.keys, own_name());
    let public = settings(db)?.public_url.map(|own| own.0);
    let mut addresses: Vec<_> = public.into_iter().chain(app.reach.all(&app.url)).map(Origin).collect();
    if addresses.is_empty() {
        addresses.push(Origin(app.url.clone()));
    }
    addresses.truncate(8);
    let box_sig = keys.sign(&roster::vouches_for_box(&keys.id, &keys.sealed_public));
    let os = Some(host::OS).filter(|os| ["linux", "macos", "windows"].contains(os)).map(str::to_string);
    let addresses = Items(addresses);
    let (core_id, public_key) = (keys.id.clone(), keys.public.clone());
    Ok(Card { core_id, name, public_key, sealed: keys.sealed_public.clone(), box_sig, addresses, os })
}

/// Puts what this machine says of itself in the list, where another one may have an older word on it. As long as it does
/// not listen everywhere yet, what it said before stands.
fn speak(tx: &Tx, roster: &mut Roster) -> Result<()> {
    let (card, rev) = (card(tx, tx.app)?, roster.next());
    // Looked at last, for that is said before the addresses change.
    if !tx.app.reach.is_grouped() {
        return Ok(());
    }
    if let Some(own) = roster.cores.get_mut(&card.core_id).filter(|own| own.card != card) {
        (own.card, own.rev) = (card, rev);
    }
    Ok(())
}

/// The addresses of this machine may have changed.
pub fn moved(app: &'static App) {
    let moved = app.write(|tx| match roster(tx)? {
        Some(_) => change(tx, |tx, roster, _| speak(tx, roster)).map(drop),
        None => Ok(()),
    });
    moved.unwrap_or_else(|error| log!("group: {error:?}"));
}

/// A page of this machine was opened at `origin`: the others let its pages in from now on, for it can be the address of
/// something that stands before this machine.
pub fn served(app: &'static App, origin: &str) {
    let own = &app.keys.id;
    let known =
        app.read(|view| Ok(roster(view)?.is_none_or(|roster| roster.addresses(own).iter().any(|it| it == origin))));
    if known.is_ok_and(|known| !known) {
        let told = app.write(|tx| {
            change(tx, |_, roster, rev| {
                let served = roster.origins.entry(own.clone()).or_insert(Served { rev, list: Items::default() });
                served.rev = rev;
                served.list.0.push(Origin(origin.into()));
                let extra = served.list.0.len().saturating_sub(roster::SERVED);
                served.list.0.drain(..extra);
                Ok(())
            })
        });
        told.map_or_else(|error| log!("group: {error:?}"), drop);
    }
}

/// Whether a page of `origin` is one of the group.
pub fn trusts(db: &Db, origin: &str) -> bool {
    roster(db).is_ok_and(|roster| roster.is_some_and(|roster| roster.serves(origin)))
}

pub fn is_in(app: &'static App) -> bool {
    app.read(|view| roster(view)).is_ok_and(|roster| roster.is_some())
}

/// Where a client is taken to another machine of the group: where that one answered last, then its other addresses.
pub fn way(view: &View, id: &str) -> Result<Option<Vec<String>>> {
    let roster = roster(view)?.filter(|roster| *id != *view.app.keys.id && roster.member(id).is_some());
    Ok(roster.map(|roster| {
        let last = view.app.group.peers.lock().get(id).and_then(|peer| peer.address.clone());
        let mut addresses = tickets::for_keys(roster.addresses(id));
        order::by_key(&mut addresses, |address| Some(address) != last.as_ref());
        addresses
    }))
}

/// Rings when somebody may have been let in or sent away.
pub fn changes(app: &App) -> watch::Receiver<()> {
    app.group.changed.subscribe()
}

/// Somebody was let in or sent away.
pub fn stir(app: &App) {
    app.group.changed.send_replace(());
}

/// The core starts: the others may have changed something, or not have heard all of it.
pub fn start(app: &'static App) -> Result<()> {
    if keys::check().is_err() {
        return Ok(());
    }
    app.write(|tx| roster(tx)?.map_or(Ok(()), |roster| keep(tx, Some(&roster))))
}

/// A device came or went.
pub fn presence(app: &'static App, caller: Caller) {
    let Caller::Paired(device, _) = caller else { return };
    if !is_in(app) {
        return;
    }
    let is_here = app.hub.lock().is_here(device);
    if !is_here {
        app.write(|tx| devices::left(tx, device)).unwrap_or_else(|error| log!("group: {error:?}"));
    }
    app.hub.lock().emit(&Presence {});
}

/// Out of the group: the others are told, and whoever is off hears it from them.
async fn leave(Ctx { app, .. }: Ctx, _: api::Empty) -> Result<Done> {
    // The others would not hear it, and it would be out for itself alone.
    keys::check()?;
    let mut last = app.read(|view| required(view))?;
    let rev = last.next();
    if let Some(own) = last.cores.get_mut(&app.keys.id) {
        (own.removed, own.rev) = (true, rev);
    }
    last.vacate();
    let told = join_all(last.members().map(|member| ask::ask::<ask::Sync>(app, member, &last)));
    let _ = timeout(FAREWELL, told).await;
    app.write(|tx| keep(tx, None))?;
    Ok(DONE)
}

fn remove(tx: &mut Tx, MachineParams { core_id }: MachineParams) -> Result<Group> {
    if core_id == tx.app.keys.id {
        refuse!(
            { "says": "group-self", "field": "coreId" },
            "One machine removes another. This one can leave its group."
        );
    }
    let gone = member(tx, &core_id)?;
    let roster = change(tx, |tx, roster, rev| {
        let member = roster.cores.get_mut(&core_id).expect("it is a member");
        (member.removed, member.rev) = (true, rev);
        // The devices it let in stay, on the word of this machine.
        for device in roster.device_keys.values_mut().filter(|it| !it.removed && it.admit.by.0 == core_id) {
            let said = roster::admits_device(&roster.id, &device.id, device.role);
            (device.admit, device.rev) = (Admission::new(&tx.app.keys, &said), rev);
        }
        roster.vacate();
        Ok(())
    })?;
    // It hears that from a machine it still listens to. If it is off now, whichever it asks later says so.
    let last = roster.clone();
    tx.then(move |app| drop(host::task::spawn(async move { ask::ask::<ask::Sync>(app, &gone, &last).await })));
    for_owner(tx, &roster)
}

/// The machine that has a role, and how many times that changed.
type Role = fn(&mut Roster) -> (&mut Option<MachineId>, &mut Option<u64>);

fn entrust(tx: &mut Tx, to: Option<String>, role: Role) -> Result<Group> {
    if to.as_ref().is_some_and(|id| member(tx, id).is_err()) {
        let why = "coreId: expected the id of a machine of this group, or null";
        return Err(Error::Wrong(why.into(), json!({ "field": "coreId" })));
    }
    let to = to.map(MachineId);
    let roster = change(tx, |_, roster, _| {
        let (home, rev) = role(roster);
        if *home != to {
            (*home, *rev) = (to, Some(rev.unwrap_or_default() + 1));
        }
        Ok(())
    })?;
    for_owner(tx, &roster)
}
