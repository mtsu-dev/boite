//! The Boites of other people, linked to this one so that their agents and owners write to each other, and that see of
//! it what its owner opened to them and nothing else.
//!
//! One of the two is called and the other calls: a machine that is shared in Tailscale is reached and reaches nobody.
//! The [link](link) that the caller keeps open carries what [both ask](ask) of each other, signed and sealed as between
//! the machines of a group. Whoever comes in had an [invitation](invite), and [spent](join) it.
//!
//! One that a machine of a [group] is linked to is the contact of all of them: the others [know](copies) what of theirs
//! is open to it, and it [reaches](relay) that, and they [it](through), by the one that is linked. An agent of one that
//! has nothing for it [writes](route) to it all the same, and hears back in a [mailbox](mailboxes).
//! Once the group chose a machine for its mochis, its contacts [go over](handing) to that one by themselves, and so does
//! this Boite [follow](follow) a contact.
//!
//! What a contact [reaches](reach) is a project that was opened to it, or a conversation that one of its own was put in
//! [touch](relations) with. The rest it [asks](requests) for. Its [letters](mail) wait for the owner, and what an agent
//! read of them [holds](held) the tools of the owner back. What they ask is settled by a [mochi](operator), when there is
//! one. Two of their projects can also [belong together](shared).

mod answers;
mod ask;
mod barred;
mod call;
mod carry;
pub mod copies;
mod decide;
mod edit;
mod elsewhere;
mod face;
mod fingerprint;
mod flags;
mod follow;
mod former;
mod funnel;
mod handing;
mod handover;
mod held;
mod hello;
mod invite;
mod join;
mod lan;
mod link;
pub mod machines;
mod mail;
mod mailboxes;
mod messages;
pub mod mirror;
mod notice;
pub mod offer;
mod operations;
mod operator;
mod public;
mod reach;
mod relations;
pub mod relay;
mod remote;
mod repository;
mod requests;
pub mod route;
mod rules;
mod shared;
mod shares;
mod since;
mod state;
mod sync;
mod taken;
mod tell;
pub mod through;
mod tier;
mod whom;

pub use ask::hear;
pub use face::face;
use face::{Card, card, own_face};
pub use former::{Former, Heard, take_over};
pub use held::{copied, hold, read, refuse_around, refuse_letter, refuse_tool, refuse_turn, started};
pub use hello::greet;
pub use invite::{due, is_awaited};
pub use join::{ROUTE as JOIN, welcome};
pub use lan::{doors, is_awaited as is_awaited_near, lets_in};
pub use link::ROUTE as LINK;
pub use mail::{is_open, is_outside, kept_out, letter};
pub use operator::{
    APPROVALS, Former as FormerOperator, catch_up, closed as card_closed, hides, is_card, is_it as is_operator,
    leaves as operator_leaves, moved as mochi_moved,
};
pub use reach::closed;
pub use relations::left;
pub use remote::{directory, look, search};
pub use requests::{late, of_thread as requests};
pub use shared::{
    Former as FormerShared, FormerWork, base, belongs, bound, caught, check_files, check_offer, drop_job, end_job,
    ended as work_ended, gone as shared_gone, job, refuse_pieces, refuse_turn as refuse_work, still, take_job,
    take_over as take_over_shared, team_changed,
};
pub use shares::KEY;
pub use since::follow_up;
use state::{own, port, shown, state};
pub use tell::{moved, tell_all};

use crate::{
    App,
    devices::tailscale,
    error::{Error, Result, log},
    group::{self, Member},
    keys, policy,
    router::{Ctx, Routes},
    settings::settings,
    store::{Db, Tx},
};
use api::{
    Time,
    contacts::{
        CancelInvites, CancelMessage, CancelRequest, CloseProject, Configure, Contact, CutRelation, Decide, DecideMail,
        Get, History, Invite, Join, MarkRead, OpenProject, Remove, Role, Say, SendHuman, SettingsParams, TailscaleKey,
        TopicHistory, Update, Updated,
    },
    policy::Rule,
    talk::{Ask, People},
    threads::{Thread, TrustContactHistory},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
};
use tokio::{sync::Notify, time::Instant};

const DOCUMENT: &str = "contacts";
const SETTINGS: &str = "contacts:settings";
/// How many contacts a machine has at most.
const MOST: usize = 32;
/// What a person reads, and what the machine of a contact recognises: whatever waits for it goes on waiting then.
const OFF: &str = "contacts are off on this machine (Settings > Experiments in Nightly and Dev builds); ask the owner to turn them on with: boite settings request contacts true --why \"<reason>\"";
const GONE: &str = "Contact removed";
const UNKNOWN: &str = "coreId: expected the core id of one of this core's contacts";

/// A contact as this machine keeps it: with its keys, and how far behind it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Known {
    #[serde(flatten, deserialize_with = "api::apart")]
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
    /// How it is reached, when another machine of the group is linked to it and this one is not.
    #[serde(skip)]
    through: Option<copies::Through>,
    /// Its conversations that are in touch with some here, as far as another machine knows of that.
    #[serde(skip)]
    joined: Vec<copies::Joined>,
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
    /// The core started: what called somebody earlier would do so before all of it is here.
    is_up: OnceLock<()>,
    peers: Mutex<HashMap<String, Peer>>,
    /// Those this machine is going to: each has its place among the contacts already.
    joining: Mutex<HashSet<String>>,
    shared: shared::Live,
    /// What Tailscale said last of this machine, and when.
    own: tokio::sync::Mutex<Option<(Instant, tailscale::Own)>>,
    shares: shares::Live,
    public: public::Live,
    funnel: funnel::Live,
    held: lan::Held,
    leaving: machines::Live,
    /// What each machine of the group was last visited to hear.
    called: Mutex<HashMap<String, String>>,
    /// Those that may call here in the place of a contact that [moves](follow) to them.
    seats: Mutex<HashMap<String, follow::Seat>>,
    /// Where the messages go of those that come over from another machine, by that machine and the contact.
    inboxes: Mutex<HashMap<(String, String), handover::Inbox>>,
    /// Those that go over to another machine.
    hands: Mutex<HashMap<String, handing::Try>>,
    /// Rung when one of them went, or did not.
    handed: Notify,
}

#[derive(Default)]
struct Peer {
    link: Option<link::Way>,
    /// A task of this machine [calls](call) it, and is rung to do so at once.
    is_called: bool,
    /// It is no contact any more, but still hears an answer.
    leaves: bool,
    again: Arc<Notify>,
    /// Rung when there is something to [tell](tell) it.
    news: Arc<Notify>,
    /// How far its clock is ahead of this one, in milliseconds.
    ahead: i64,
    full: Option<messages::Full>,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Get, _>(|Ctx { app, .. }, _| state(app));
    routes.call::<Invite, _>(invite::make);
    routes.write::<CancelInvites>(|tx, _| invite::cancel(tx));
    routes.call::<Join, _>(join::enter);
    routes.call::<TailscaleKey, _>(shares::set);
    routes.call::<Update, _>(edit::update);
    routes.write::<Remove>(edit::remove);
    routes.write::<Configure>(|tx, SettingsParams { settings }| {
        if !(1..=3).contains(&settings.min_tier) {
            return Err(Error::Invalid("settings.minTier: expected 1, 2 or 3".into()));
        }
        tx.put_document(SETTINGS, &settings)?;
        changed(tx);
        Ok(settings)
    });
    routes.read::<History>(messages::history);
    routes.write::<Say>(messages::say);
    routes.write::<MarkRead>(messages::read);
    routes.write::<CancelMessage>(messages::cancel);
    routes.call::<OpenProject, _>(reach::open);
    routes.write::<CloseProject>(reach::close);
    routes.call::<Decide, _>(decide::decide);
    routes.write::<DecideMail>(held::decide);
    routes.write::<CancelRequest>(decide::cancel);
    routes.write::<CutRelation>(relations::cut);
    routes.read::<TopicHistory>(|view, asked| mail::topic(view, &asked));
    routes.write::<SendHuman>(mail::by_hand);
    routes.write::<TrustContactHistory>(held::trust);
    routes.read::<People>(remote::people);
    routes.call::<Ask, _>(requests::ask);
    operator::routes(routes);
    shared::routes(routes);
}

/// The core starts: the contacts are called again, and find it where they did.
pub fn start(app: &'static App) -> Result<()> {
    let _ = app.contacts.is_up.set(());
    app.write(|tx| {
        due(tx)?;
        operator::resume(tx)?;
        machines::settle(tx)?;
        shared::start(tx)?;
        tx.then(link::settle);
        tx.then(funnel::settle);
        tx.then(mirror::settle);
        tx.then(handing::settle);
        tx.then(handover::resume);
        Ok(())
    })
}

/// Gives another machine of the group all that waits for its agents and for the contacts it is linked to. Gives the
/// names of those letters.
pub async fn hand_over(app: &'static App, machine: &Member) -> Result<HashSet<String>> {
    handing::call_off(app, machine).await?;
    // A letter goes by an association that the other side has to know first.
    let mut asked = shared::hand_over(app, &machine.card.core_id).await?;
    asked.extend(mail::hand_through(app, &machine.card.core_id).await?);
    asked.extend(mailboxes::hand_over(app, machine).await?);
    Ok(asked)
}

/// When to go to it again for those.
pub fn again(tx: &Tx, machine: &str, asked: &HashSet<String>) -> Result<Option<Time>> {
    let ends = [
        shared::again(tx, machine, asked)?,
        mail::again_through(tx, machine, asked)?,
        mailboxes::again(tx, machine, asked)?,
    ];
    Ok(ends.into_iter().flatten().min())
}

/// The settings, the rules or the network changed: what is open may have to close, and the reverse.
pub fn switched(app: &'static App) {
    link::settle(app);
    link::call_all(app);
    funnel::settle(app);
    machines::switched(app);
    mirror::settle(app);
    handing::settle(app);
    handover::resume(app);
    app.reach.asked.notify_one();
    app.hub.lock().emit(&Updated {});
}

/// Whether contacts are allowed here: by the owner, who has to turn them on, and by the administrator.
fn is_on(db: &Db) -> bool {
    !policy::forbids(Rule::NetworkContacts)
        && keys::check().is_ok()
        && settings(db).is_ok_and(|settings| settings.contacts)
}

/// Whether there is anybody to write to.
pub fn has_some(db: &Db) -> Result<bool> {
    Ok(is_on(db) && !copies::everybody(db)?.is_empty())
}

/// Whether the administrator lets the network carry it that a contact came by.
fn is_carried(known: &Known) -> bool {
    !known.lan || !policy::forbids(Rule::NetworkLan)
}

fn check(db: &Db) -> Result<()> {
    policy::check(Rule::NetworkContacts)?;
    keys::check()?;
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
    app.read(|view| Ok(find(view, id)?.is_some())).unwrap_or_default()
}

/// Whether this is a contact of this machine, or one that something here is open to.
pub fn is_close(db: &Db, id: &str) -> Result<bool> {
    Ok(copies::close(db)?.iter().any(|known| known.core_id == id))
}

/// Whether this is the core of a contact, whichever machine is linked to it.
pub fn knows(db: &Db, id: &str) -> Result<bool> {
    Ok(copies::met(db, id)?.is_some())
}

/// A conversation is not what it was, for the contacts that look at its project.
pub fn thread_changed(tx: &mut Tx, thread: &Thread) {
    if let Err(error) = shared::thread_changed(tx, thread) {
        log!("contacts: a change of {} is not told: {error:?}", thread.id);
    }
}

/// There is something new to see of the contacts.
pub fn changed(tx: &mut Tx) {
    tx.emit(&Updated {});
    tx.then(mirror::settle);
    tx.then(handing::settle);
}

/// There is something new for one of them.
pub fn call(tx: &mut Tx, id: &str) -> Result<()> {
    if let Some(through) = copies::met(tx, id)?.and_then(|known| known.through) {
        return group::call(tx, &through.machine);
    }
    let id = id.to_owned();
    tx.then(move |app| tell::news(app, &id));
    Ok(())
}

fn keep(tx: &mut Tx, list: &[Known]) -> Result<()> {
    tx.put_document(DOCUMENT, &list)?;
    changed(tx);
    tx.then(link::settle);
    mailboxes::settle(tx)?;
    shared::settle(tx)
}

fn change(tx: &mut Tx, id: &str, change: impl FnOnce(&mut Known) -> Result<()>) -> Result<Known> {
    let mut list = list(tx)?;
    let known = list.iter_mut().find(|contact| contact.core_id == id).ok_or_else(|| Error::Invalid(UNKNOWN.into()))?;
    change(known)?;
    let known = known.clone();
    keep(tx, &list)?;
    Ok(known)
}

/// What to call one so that it is told from the others: `name`, or that with a number.
fn free(list: &[Known], name: &str) -> String {
    let is_taken = |name: &str| list.iter().any(|contact| contact.name.to_lowercase() == name.to_lowercase());
    let others = (2..).map(|n| format!("{name} {n}"));
    std::iter::once(name.to_string()).chain(others).find(|name| !is_taken(name)).unwrap_or_default()
}

/// Adds one that came in, or that this machine came to.
fn add(tx: &mut Tx, card: Card, role: Role, url: Option<String>, lan: bool) -> Result<Known> {
    let mut list = list(tx)?;
    let shown = Contact {
        core_id: card.core_id,
        name: free(&list, &card.machine),
        machine: card.machine,
        fingerprint: fingerprint::fingerprint([&tx.app.keys.public, &card.public_key]),
        role,
        url,
        lan,
        added_at: tx.now,
        ..Contact::default()
    };
    let (public_key, sealed) = (card.public_key, card.sealed);
    let known = Known { shown, public_key, sealed, sync_pending: 1, announced: None, through: None, joined: vec![] };
    list.push(known.clone());
    keep(tx, &list)?;
    Ok(known)
}
