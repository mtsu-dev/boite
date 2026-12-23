//! The Boites of other people, linked to this one so that their agents and owners write to each other, and that see of
//! it what its owner opened to them and nothing else.
//!
//! One of the two is called and the other calls: a machine that is shared in Tailscale is reached and reaches nobody.
//! The [link](link) that the caller keeps open carries what [both ask](ask) of each other, signed and sealed as between
//! the machines of a group. Whoever comes in had an [invitation](invite), and [spent](join) it.

mod ask;
mod call;
mod fingerprint;
mod hello;
mod invite;
mod join;
mod link;
mod messages;
mod operations;
mod sync;
mod tell;

pub use ask::hear;
pub use hello::greet;
pub use invite::{due, is_awaited};
pub use join::{ROUTE as JOIN, welcome};
pub use link::ROUTE as LINK;

use crate::{
    App,
    devices::tailscale,
    error::{Error, Result, refuse},
    group, policy,
    router::{Ctx, Routes},
    settings::settings,
    store::{Db, Tx},
    words,
};
use api::{
    DONE, Done, Time,
    contacts::{
        CancelInvites, CancelMessage, Configure, Contact, ContactParams, Get, History, Invite, Join, Lan, LanBlock,
        Link, MarkRead, Own, Reachable, Remove, Role, Say, SettingsParams, State, Tailscale, Update, UpdateParams,
        Updated,
    },
    policy::Rule,
    rules::MachineId,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    ops::{Deref, DerefMut},
    sync::Arc,
    time::Duration,
};
use tokio::{sync::Notify, time::Instant};

const DOCUMENT: &str = "contacts";
const SETTINGS: &str = "contacts:settings";
/// How many contacts a machine has at most.
const MOST: usize = 32;
/// How long this machine keeps the name it was told to have in its tailnet.
const NAMED: Duration = Duration::from_secs(60);
/// What a person reads, and what the machine of a contact recognises: whatever waits for it goes on waiting then.
const OFF: &str = "contacts are off on this machine (Settings > Experiments in Nightly and Dev builds); ask the owner to turn them on with: boite settings request contacts true --why \"<reason>\"";
const UNKNOWN: &str = "coreId: expected the core id of one of this core's contacts";

/// A contact as this machine keeps it: with its keys, and how far behind it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Known {
    #[serde(flatten)]
    shown: Contact,
    public_key: String,
    #[serde(rename = "box")]
    sealed: String,
    /// Grows with each change that the contact has to hear of, and is 0 once it heard the last.
    #[serde(default)]
    sync_pending: u64,
    /// Where it said last that it answers. The owner may have written another address since, which holds until it says
    /// something new.
    #[serde(default, skip_serializing_if = "api::none")]
    announced: Option<String>,
}

impl Deref for Known {
    type Target = Contact;

    fn deref(&self) -> &Contact {
        &self.shown
    }
}

impl DerefMut for Known {
    fn deref_mut(&mut self) -> &mut Contact {
        &mut self.shown
    }
}

/// What is known of the contacts only while the core runs.
#[derive(Default)]
pub struct Live {
    peers: Mutex<HashMap<String, Peer>>,
    /// Those this machine is going to: each has its place among the contacts already.
    joining: Mutex<HashSet<String>>,
    /// The name of this machine in its tailnet, and when that was asked.
    name: tokio::sync::Mutex<Option<(Instant, Option<String>)>>,
}

#[derive(Default)]
struct Peer {
    link: Option<link::Way>,
    /// A task of this machine [calls](call) it, and is rung to do so at once.
    is_called: bool,
    again: Arc<Notify>,
    /// Rung when there is something to [tell](tell) it.
    news: Arc<Notify>,
    /// How far its clock is ahead of this one, in milliseconds.
    ahead: i64,
    often: ask::Often,
    full: Option<messages::Full>,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(|Ctx { app, .. }, _| state(app));
    routes.call::<Invite, _>(invite::make);
    routes.write::<CancelInvites>(|tx, _| invite::cancel(tx));
    routes.call::<Join, _>(join::enter);
    routes.call::<Update, _>(update);
    routes.write::<Remove>(remove);
    routes.write::<Configure>(|tx, SettingsParams { settings }| {
        if !(1..=3).contains(&settings.min_tier) {
            return Err(Error::Invalid("settings.minTier: expected 1, 2 or 3".into()));
        }
        tx.put_document(SETTINGS, &settings)?;
        tx.emit(&Updated {});
        Ok(settings)
    });
    routes.read::<History>(messages::history);
    routes.write::<Say>(messages::say);
    routes.write::<MarkRead>(messages::read);
    routes.write::<CancelMessage>(messages::cancel);
}

/// The core starts: the contacts are called again.
pub fn start(app: &'static App) -> Result<()> {
    app.write(|tx| {
        due(tx)?;
        tx.then(link::settle);
        Ok(())
    })
}

/// The settings, the rules or the network changed: what is open may have to close, and the reverse.
pub fn switched(app: &'static App) {
    link::settle(app);
    link::call_all(app);
    app.reach.asked.notify_one();
    app.hub.lock().emit(&Updated {});
}

/// Whether contacts are allowed here: by the owner, who has to turn them on, and by the administrator.
fn is_on(db: &Db) -> bool {
    !policy::forbids(Rule::NetworkContacts) && settings(db).is_ok_and(|settings| settings.contacts)
}

fn check(db: &Db) -> Result<()> {
    policy::check(Rule::NetworkContacts)?;
    if settings(db)?.contacts { Ok(()) } else { Err(Error::Because(OFF.into(), json!({ "reason": "contacts-off" }))) }
}

fn list(db: &Db) -> Result<Vec<Known>> {
    db.document(DOCUMENT)
}

fn find(db: &Db, id: &str) -> Result<Option<Known>> {
    Ok(list(db)?.into_iter().find(|contact| contact.core_id == id))
}

fn get(db: &Db, id: &str) -> Result<Known> {
    find(db, id)?.ok_or_else(|| Error::Invalid(UNKNOWN.into()))
}

/// Whether what asks is a contact, and no machine of the owner.
pub fn is_one(app: &'static App, id: &str) -> bool {
    app.read(|view| knows(view, id)).unwrap_or_default()
}

pub fn knows(db: &Db, id: &str) -> Result<bool> {
    Ok(find(db, id)?.is_some())
}

fn keep(tx: &mut Tx, list: &[Known]) -> Result<()> {
    tx.put_document(DOCUMENT, &list)?;
    tx.emit(&Updated {});
    tx.then(link::settle);
    Ok(())
}

fn change(tx: &mut Tx, id: &str, change: impl FnOnce(&mut Known) -> Result<()>) -> Result<Known> {
    let mut list = list(tx)?;
    let known = list.iter_mut().find(|contact| contact.core_id == id).ok_or_else(|| Error::Invalid(UNKNOWN.into()))?;
    change(known)?;
    let known = known.clone();
    keep(tx, &list)?;
    Ok(known)
}

/// Adds one that came in, or that this machine came to.
fn add(tx: &mut Tx, card: Card, role: Role, url: Option<String>, lan: bool) -> Result<Known> {
    let mut list = list(tx)?;
    let is_taken = |name: &str| list.iter().any(|contact| contact.name.to_lowercase() == name.to_lowercase());
    let others = (2..).map(|n| format!("{} {n}", card.machine));
    let name = std::iter::once(card.machine.clone()).chain(others).find(|name| !is_taken(name));
    let shown = Contact {
        core_id: card.core_id,
        name: name.unwrap_or_default(),
        machine: card.machine,
        fingerprint: fingerprint::fingerprint([&tx.app.keys.public, &card.public_key]),
        role,
        url,
        lan,
        added_at: tx.now,
        ..Contact::default()
    };
    let known = Known { shown, public_key: card.public_key, sealed: card.sealed, sync_pending: 1, announced: None };
    list.push(known.clone());
    keep(tx, &list)?;
    Ok(known)
}

/// What one side gives the other of itself.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    core_id: String,
    public_key: String,
    #[serde(rename = "box")]
    sealed: String,
    machine: String,
}

fn card(db: &Db, app: &App) -> Result<Card> {
    let keys = &app.keys;
    let (core_id, public_key, sealed) = (keys.id.clone(), keys.public.clone(), keys.sealed_public.clone());
    Ok(Card { core_id, public_key, sealed, machine: face(db)?.unwrap_or_else(group::own_name) })
}

/// The name of the group, once a machine of it speaks for all of them: a contact sees one Boite then.
pub fn face(db: &Db) -> Result<Option<String>> {
    let roster = group::roster(db)?.filter(|roster| roster.bots_home.is_some());
    Ok(roster.map(|roster| words::start(roster.name.trim(), 100)).filter(|name| !name.is_empty()))
}

/// Every contact is to hear again who this is.
pub fn tell_all(tx: &mut Tx) -> Result<()> {
    let mut list = list(tx)?;
    list.iter_mut().for_each(|known| known.sync_pending += 1);
    tx.put_document(DOCUMENT, &list)?;
    tx.then(move |app| list.iter().for_each(|known| tell::news(app, &known.core_id)));
    Ok(())
}

/// What is shown of a contact.
fn shown(app: &App, db: &Db, known: &Known) -> Result<Contact> {
    let is_open = app.contacts.peers.lock().get(&known.core_id).is_some_and(|peer| peer.link.is_some());
    let link = match known.role {
        _ if is_open => Link::Connected,
        Role::Guest if is_on(db) => Link::Connecting,
        Role::Guest | Role::Host => Link::Offline,
    };
    Ok(Contact { link, latest: messages::latest(db, &known.core_id)?, ..known.shown.clone() })
}

async fn state(app: &'static App) -> Result<State> {
    let fqdn = name(app).await;
    app.read(|view| {
        let contacts = list(view)?.iter().map(|known| shown(app, view, known)).collect::<Result<_>>()?;
        Ok(State {
            own: Own { core_id: MachineId(app.keys.id.clone()), machine: group::own_name() },
            contacts,
            requests: vec![],
            settings: view.document(SETTINGS)?,
            tailscale: Tailscale { fqdn, api_key: false, policy: Reachable::Unknown, policy_fix: None },
            invitations: invite::open(view, Time::now())?.len(),
            internet: true,
            lan: Lan { url: None, blocked: Some(LanBlock::None) },
        })
    })
}

/// The name that this machine has in its tailnet.
async fn name(app: &'static App) -> Option<String> {
    let mut known = app.contacts.name.lock().await;
    match &*known {
        Some((at, name)) if at.elapsed() < NAMED => name.clone(),
        _ => {
            let name = tailscale::name(app).await;
            *known = Some((Instant::now(), name.clone()));
            name
        }
    }
}

async fn update(
    Ctx { app, .. }: Ctx,
    UpdateParams { core_id: id, name, trusted, url }: UpdateParams,
) -> Result<Contact> {
    let before = app.read(|view| {
        if trusted == Some(true) || url.is_some() {
            check(view)?;
        }
        get(view, &id)
    })?;
    let name = name.map(|name| words::text("name", &name, 100, true)).transpose()?;
    let url = match url {
        Some(_) if before.role == Role::Host => return Err(Error::Refused(CALLED.into())),
        Some(url) => {
            let url = invite::origin(&url, "url")?;
            invite::check_name(&url, "url").await?;
            Some(url)
        }
        None => None,
    };
    let known = app.write(|tx| {
        if url.is_some() {
            check(tx)?;
        }
        let is_other = |other: &&Known| other.core_id != id;
        if let Some(name) = &name
            && list(tx)?.iter().filter(is_other).any(|other| other.name.to_lowercase() == name.to_lowercase())
        {
            return Err(Error::Invalid("name: expected a name no other contact has".into()));
        }
        let known = change(tx, &id, |known| {
            if let Some(url) = &url {
                // The other side may have taken the call meanwhile.
                if known.role == Role::Host {
                    refuse!("{CALLED}");
                }
                let before = known.url.replace(url.clone());
                known.announced = known.announced.take().or(before);
                known.lan = false;
            }
            known.name = name.unwrap_or_else(|| known.name.clone());
            known.trusted = trusted.unwrap_or(known.trusted);
            Ok(())
        })?;
        if url.is_some() {
            let id = id.clone();
            tx.then(move |app| link::call_again(app, &id));
        }
        Ok(known)
    })?;
    app.read(|view| shown(app, view, &known))
}

const CALLED: &str =
    "url: this contact dials this core, which keeps no address for it; change it on the contact's side";

fn remove(tx: &mut Tx, ContactParams { core_id: id }: ContactParams) -> Result<Done> {
    get(tx, &id)?;
    let mut list = list(tx)?;
    list.retain(|contact| contact.core_id != id);
    keep(tx, &list)?;
    messages::forget(tx, &id)?;
    tx.then(move |app| link::close(app, &id));
    Ok(DONE)
}
