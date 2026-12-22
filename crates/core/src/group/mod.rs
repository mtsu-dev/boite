//! The machines of one owner as one: each lets in the devices of all, and asks the others for what they have.
//!
//! There is no server. Every machine keeps the same [list](roster), changes it in its own name and tells the others,
//! who add what they know. Whatever one wants of another is an [operation](ask) that it asks for, signed and sealed.
//! Something that waits for a machine that is off waits in the journal, and a [timer](Timer::Visit) tries again. A
//! machine whose group agrees asks nobody anything.
//!
//! A machine comes in with an [invitation](join). A client goes [from one to another](clients) with its own key or a
//! ticket, or [through](relay) one that reaches the other.

pub mod ask;
mod clients;
mod join;
mod notify;
mod readers;
mod roster;
pub mod seal;

use crate::{
    App, Caller, devices,
    error::{Error, Result, log, refuse},
    moves,
    router::{Ctx, Routes},
    server,
    settings::settings,
    store::{Db, Tx, View},
    talk::abroad,
    team::far,
    timers::{self, Timer},
};
use api::{
    DONE, Done, Time,
    group::{
        Create, Get, Group, HomeParams, Invite, Join, Leave, Machine, MachineParams, NameParams, Presence, Remove,
        Rename, SetBotsHome, SetSettingsHome, Updated,
    },
    rules::{Items, MachineId, Origin},
};
use futures_util::future::join_all;
use parking_lot::Mutex;
use roster::{Admission, Card, Served};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    sync::Arc,
    time::Duration,
};
use tokio::{sync::watch, time::timeout};

pub use ask::{ROUTE as ASK, first, hear};
pub use clients::{admit, end, enter, refuse_removed, sign_in};
pub use join::{ROUTE as JOIN, unknown, welcome};
pub use notify::{away, forward, subscribed};
pub use readers::may_read;
pub use roster::{Member, Roster};

const DOCUMENT: &str = "group";
/// When each machine last said something.
const SEEN: &str = "group.seen";
/// How often that is written down.
const NOTED: Duration = Duration::from_secs(60);
/// How long to wait for a machine that did not answer, at first and at most.
const AGAIN: Duration = Duration::from_secs(15);
const AT_MOST: Duration = Duration::from_secs(5 * 60);
/// How long a machine that leaves waits for the others to hear of it.
const FAREWELL: Duration = Duration::from_secs(6);

/// What is known of the group only while the core runs.
#[derive(Default)]
pub struct Live {
    peers: Mutex<HashMap<String, Peer>>,
    invited: Mutex<HashMap<String, join::Invited>>,
    /// Rung when a machine or a device may have been sent away.
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct Peer {
    /// Where it answered last.
    address: Option<String>,
    /// How far its clock is ahead of ours, in milliseconds.
    ahead: i64,
    /// The list it has, as far as is known.
    has: Option<Roster>,
    /// How many times in a row it was asked, without a word from it since.
    missed: u32,
    /// Whether the last time it did not answer.
    away: bool,
    noted: Option<Time>,
    /// One visit at a time.
    turn: Arc<tokio::sync::Mutex<()>>,
}

pub fn routes(routes: &mut Routes) {
    routes.read::<Get>(|view, _| {
        let device = devices::own(view, view.caller).ok().and_then(|paired| paired.device().map(str::to_string));
        roster(view)?.map(|roster| shown(view, &roster, device)).transpose()
    });
    routes.write::<Create>(|tx, NameParams { name }| {
        let name = group_name(&name)?;
        if let Some(Roster { name, .. }) = roster(tx)? {
            refuse!("This machine already belongs to the group {name}. Leave it before starting another.");
        }
        let roster = create(tx, name)?;
        for_owner(tx, &roster)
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
    readers::routes(routes);
}

/// The list, if this machine is in a group.
pub fn roster(db: &Db) -> Result<Option<Roster>> {
    db.document(DOCUMENT)
}

fn required(db: &Db) -> Result<Roster> {
    roster(db)?.ok_or_else(|| Error::Refused("This machine belongs to no group.".into()))
}

/// A machine that is in the group.
pub fn member(db: &Db, id: &str) -> Result<Member> {
    let member = roster(db)?.and_then(|roster| roster.member(id).cloned());
    member.ok_or_else(|| Error::Refused(format!("{id} is not a machine of this group.")))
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

/// Starts a group of this machine alone: the only one that ever lets itself in.
fn create(tx: &mut Tx, name: String) -> Result<Roster> {
    let (keys, id) = (&tx.app.keys, roster::new_id());
    let own = MachineId(keys.id.clone());
    let admit = Admission { by: own.clone(), sig: keys.sign(&roster::admits_machine(&id, &own.0, 1)) };
    let member = Member { card: card(tx, tx.app)?, epoch: 1, admit, rev: 1, removed: false };
    let roster = Roster {
        id,
        name,
        name_rev: None,
        settings_home: None,
        settings_home_rev: None,
        bots_home: None,
        bots_home_rev: None,
        founder: own.clone(),
        cores: BTreeMap::from([(own.0, member)]),
        devices: BTreeMap::new(),
        device_keys: BTreeMap::new(),
        origins: BTreeMap::new(),
    };
    keep(tx, Some(&roster))?;
    Ok(roster)
}

/// The list of this machine, which has one from now on.
fn ensure(tx: &mut Tx) -> Result<Roster> {
    roster(tx)?.map_or_else(|| create(tx, roster::named(&server::machine_name(), 80, "Boite")), Ok)
}

/// Changes the list in the name of this machine. `change` is told the count of what it writes.
fn change(tx: &mut Tx, change: impl FnOnce(&Tx, &mut Roster, u64) -> Result<()>) -> Result<Roster> {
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
    tx.put_document(DOCUMENT, &roster)?;
    clients::settle(tx, roster)?;
    abroad::settle(tx)?;
    far::settle(tx)?;
    tx.execute("DELETE FROM timers WHERE what LIKE '{\"Visit\":%'", [])?;
    let own = &app.keys.id;
    let others = roster.into_iter().flat_map(Roster::members).map(|member| &member.card.core_id);
    for id in others.filter(|id| *id != own) {
        timers::set(tx, &Timer::Visit(id.clone()), tx.now)?;
    }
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
    let os = Some(env::consts::OS).filter(|os| ["linux", "macos", "windows"].contains(os)).map(str::to_string);
    let addresses = Items(addresses);
    let (core_id, public_key) = (keys.id.clone(), keys.public.clone());
    Ok(Card { core_id, name, public_key, sealed: keys.sealed_public.clone(), box_sig, addresses, os })
}

/// Puts what this machine says of itself in the list, where another one may have an older word on it.
fn speak(tx: &Tx, roster: &mut Roster) -> Result<()> {
    let (card, rev) = (card(tx, tx.app)?, roster.next());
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
        let mut addresses = clients::for_keys(roster.addresses(id));
        addresses.sort_by_key(|address| Some(address) != last.as_ref());
        addresses
    }))
}

/// Rings when somebody may have been sent away.
pub fn changes(app: &App) -> watch::Receiver<()> {
    app.group.changed.subscribe()
}

/// Somebody was sent away.
pub fn stir(app: &App) {
    app.group.changed.send_replace(());
}

/// Goes on in the group of the Boite that this core takes the place of.
pub fn take_over(tx: &mut Tx, list: &Roster) -> Result<()> {
    list.check()?;
    match list.member(&tx.app.keys.id) {
        Some(_) if roster(tx)?.is_none() => keep(tx, Some(list)),
        _ => Ok(()),
    }
}

/// The core starts: the others may have changed something, or not have heard all of it.
pub fn start(app: &'static App) -> Result<()> {
    app.write(|tx| roster(tx)?.map_or(Ok(()), |roster| keep(tx, Some(&roster))))
}

/// Something waits for a machine: it is visited now, even if it did not answer before.
pub fn call(tx: &mut Tx, id: &str) -> Result<()> {
    timers::set(tx, &Timer::Visit(id.into()), tx.now)
}

/// Tells a machine all that waits for it. Until it answers, this is tried again, less and less often.
pub fn visit(tx: &mut Tx, id: String) -> Result<()> {
    let Some(member) = roster(tx)?.and_then(|roster| roster.member(&id).cloned()) else { return Ok(()) };
    let missed = {
        let mut peers = tx.app.group.peers.lock();
        let peer = peers.entry(id.clone()).or_default();
        peer.missed += 1;
        peer.missed
    };
    // It stands for a visit that the end of the core cuts short.
    timers::set(tx, &Timer::Visit(id.clone()), tx.now + AT_MOST.min(AGAIN * (1 << (missed - 1).min(8))))?;
    tx.then(move |app| {
        tokio::spawn(async move {
            let turn = app.group.peers.lock().entry(id.clone()).or_default().turn.clone();
            let _turn = turn.lock().await;
            match tell(app, &member).await {
                Ok(()) => return,
                // It is off, or out of reach: that is no news.
                Err(Error::Unavailable(_)) => {}
                Err(error) => log!("group: {}: {error:?}", member.card.name),
            }
            app.group.peers.lock().entry(id.clone()).or_default().away = true;
            if let Err(error) = app.write(|tx| abroad::unreachable(tx, &id)) {
                log!("group: {error:?}");
            }
        });
    });
    Ok(())
}

/// Whether a machine has the list as it is.
fn agrees(db: &Db, app: &App, id: &str) -> Result<bool> {
    let mine = roster(db)?;
    Ok(app.group.peers.lock().get(id).is_some_and(|peer| peer.has.is_some() && peer.has == mine))
}

async fn tell(app: &'static App, member: &Member) -> Result<()> {
    let id = &member.card.core_id;
    if !app.read(|view| agrees(view, app, id))? {
        let mine = app.read(|view| required(view))?;
        let told = ask::ask::<ask::Sync>(app, member, &mine).await?;
        if let Some(theirs) = told.roster {
            theirs.check()?;
            // What it answered counts if it still is one of us.
            app.write(|tx| if self::member(tx, id).is_ok() { absorb(tx, id, &theirs).map(drop) } else { Ok(()) })?;
        }
    }
    let moved = moves::confirm(app, member).await;
    let asked = abroad::hand_over(app, member).await?;
    far::news::hand_over(app, member).await?;
    moved?;
    app.write(|tx| match again(tx, id, &asked)? {
        // The list changed meanwhile: the timer is set for that already.
        _ if !agrees(tx, app, id)? => Ok(()),
        Some(again) => timers::set(tx, &Timer::Visit(id.clone()), again),
        None => timers::unset(tx, &Timer::Visit(id.clone())),
    })
}

/// When a machine is to be visited again, if something still waits for it after the letters that were `asked` about.
fn again(tx: &Tx, id: &str, asked: &HashSet<String>) -> Result<Option<Time>> {
    if moves::waits(tx, id)? {
        return Ok(Some(tx.now));
    }
    let news = far::news::again(tx, tx.now, id)?;
    Ok(abroad::again(tx, id, asked)?.into_iter().chain(news).min())
}

/// Adds what another machine knows. Gives the list as it is then, or none if it takes this machine out.
fn absorb(tx: &mut Tx, from: &str, theirs: &Roster) -> Result<Option<Roster>> {
    let Some(mine) = roster(tx)? else { return Ok(None) };
    if theirs.id != mine.id {
        refuse!("This machine belongs to another group.");
    }
    let mut merged = roster::merge(&mine, theirs);
    if merged.member(&tx.app.keys.id).is_none() {
        log!("group: this machine was removed from the group {}", mine.name);
        keep(tx, None)?;
        return Ok(None);
    }
    speak(tx, &mut merged)?;
    merged.check()?;
    if merged != mine {
        keep(tx, Some(&merged))?;
    }
    if merged == *theirs {
        let (from, has) = (from.to_string(), Some(merged.clone()));
        // What else waits for it still does.
        match again(tx, &from, &HashSet::new())? {
            Some(now) => timers::set(tx, &Timer::Visit(from.clone()), now)?,
            None => timers::unset(tx, &Timer::Visit(from.clone()))?,
        }
        tx.then(move |app| {
            let mut peers = app.group.peers.lock();
            let peer = peers.entry(from).or_default();
            (peer.has, peer.missed) = (has, 0);
        });
    }
    Ok(Some(merged))
}

/// A machine said something, so it is there: what waits for it goes now.
fn heard(app: &'static App, id: &str) -> Result<()> {
    let now = Time::now();
    let (was_away, is_news) = {
        let mut peers = app.group.peers.lock();
        let peer = peers.entry(id.into()).or_default();
        let is_news = peer.noted.is_none_or(|noted| now - noted >= NOTED);
        if is_news {
            peer.noted = Some(now);
        }
        peer.missed = 0;
        (std::mem::take(&mut peer.away), is_news)
    };
    if !was_away && !is_news {
        return Ok(());
    }
    app.write(|tx| {
        if is_news {
            let mut seen: BTreeMap<String, Time> = tx.document(SEEN)?;
            seen.insert(id.into(), now);
            tx.put_document(SEEN, &seen)?;
            tx.emit(&Presence {});
        }
        let sooner = "UPDATE timers SET at = ?2 WHERE what = ?1 AND at > ?2";
        if was_away && tx.execute(sooner, (serde_json::to_string(&Timer::Visit(id.into()))?, now))? > 0 {
            tx.then(|app| app.timers.notify_one());
        }
        Ok(())
    })
}

/// A device came or went.
pub fn presence(app: &'static App, caller: Caller) {
    if matches!(caller, Caller::Paired(..)) && is_in(app) {
        app.hub.lock().emit(&Presence {});
    }
}

/// Out of the group: the others are told, and whoever is off hears it from them.
async fn leave(Ctx { app, .. }: Ctx, _: api::Empty) -> Result<Done> {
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
        refuse!("One machine removes another. This one can leave its group.");
    }
    let gone = member(tx, &core_id)?;
    let roster = change(tx, |tx, roster, rev| {
        let member = roster.cores.get_mut(&core_id).expect("it is a member");
        (member.removed, member.rev) = (true, rev);
        // The devices it let in stay, on the word of this machine.
        for device in roster.device_keys.values_mut().filter(|it| !it.removed && it.admit.by.0 == core_id) {
            let sig = tx.app.keys.sign(&roster::admits_device(&roster.id, &device.id, device.role));
            (device.admit, device.rev) = (Admission { by: MachineId(tx.app.keys.id.clone()), sig }, rev);
        }
        roster.vacate();
        Ok(())
    })?;
    // It hears that from a machine it still listens to. If it is off now, whichever it asks later says so.
    let last = roster.clone();
    tx.then(move |app| drop(tokio::spawn(async move { ask::ask::<ask::Sync>(app, &gone, &last).await })));
    for_owner(tx, &roster)
}

/// The machine that has a role, and how many times that changed.
type Role = fn(&mut Roster) -> (&mut Option<MachineId>, &mut Option<u64>);

fn entrust(tx: &mut Tx, to: Option<String>, role: Role) -> Result<Group> {
    if let Some(id) = &to {
        member(tx, id)?;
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

fn for_owner(db: &Tx, roster: &Roster) -> Result<Group> {
    show(db, db.app, roster, None, true)
}

fn shown(view: &View, roster: &Roster, device: Option<String>) -> Result<Group> {
    let sees_all = !view.caller.is_guest();
    show(view, view.app, roster, device, sees_all)
}

/// The group as a client sees it. `sees_all` is for the owner: a device is shown no other device.
fn show(db: &Db, app: &App, roster: &Roster, device: Option<String>, sees_all: bool) -> Result<Group> {
    let mut seen: BTreeMap<String, Time> = db.document(SEEN)?;
    let cores = roster.members().map(|Member { card, epoch, .. }| Machine {
        core_id: card.core_id.clone(),
        name: card.name.clone(),
        os: card.os.clone(),
        addresses: roster.addresses(&card.core_id),
        epoch: *epoch,
        last_seen_at: seen.remove(&card.core_id),
    });
    let home =
        |home: &Option<MachineId>| home.as_ref().filter(|id| roster.member(&id.0).is_some()).map(|id| id.0.clone());
    let mut devices = clients::shown(db, app, roster)?;
    devices.retain(|other| sees_all || Some(&other.id) == device.as_ref());
    Ok(Group {
        id: roster.id.clone(),
        name: roster.name.clone(),
        own: app.keys.id.clone(),
        cores: cores.collect(),
        devices,
        device,
        settings_home: home(&roster.settings_home),
        bots_home: home(&roster.bots_home),
    })
}
