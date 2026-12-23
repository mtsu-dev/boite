//! Who hears that something in an association changed: the clients here that asked, and the other side for the clients
//! there. It asks for a minute at a time, and again before that is over, so one that is gone hears nothing for long.

use super::{Asking, EVERYTHING, Kept, get, of_project, queue, work};
use crate::{
    App,
    error::{Error, Result, log, refuse},
    hub::{ClientId, Frame, To},
    router::Ctx,
    store::Tx,
};
use api::{
    DONE, Done, RequestId, Time,
    shared::{Actor, Changed, Kind, Scope, SubscribeParams},
    threads::Thread,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};
use tokio::{
    select,
    sync::Notify,
    time::{sleep, timeout},
};

const LEASE: Duration = Duration::from_secs(60);
const RENEW: Duration = Duration::from_secs(20);
/// How long a subscription that ended is known: what was sent before it ended may arrive after.
const ENDED: Duration = Duration::from_secs(120);
/// Changes this close are one.
const TOGETHER: Duration = Duration::from_millis(50);

#[derive(Default)]
pub struct Watched(Mutex<Watching>);

#[derive(Default)]
struct Watching {
    here: Vec<Look>,
    there: Vec<Lease>,
    /// What changed, and is told in a moment.
    news: BTreeMap<String, BTreeSet<Kind>>,
}

/// A client that looks at an association from a conversation.
#[derive(Clone)]
struct Look {
    id: String,
    client: ClientId,
    is_agent: bool,
    scope: Scope,
    /// Rung when the other side is to be asked again, or no longer.
    again: Arc<Notify>,
}

/// The other side looks.
struct Lease {
    id: String,
    contact: String,
    shared: String,
    source: Actor,
    until: Time,
    is_over: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    subscription_id: String,
    enabled: bool,
    lease_ms: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Until {
    expires_at: Time,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct News {
    /// Without it, some work changed for whoever asked for that.
    pub subscription_id: Option<String>,
    /// An older version also has a `board`.
    pub kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "api::none")]
    pub job_ids: Option<Vec<String>>,
}

pub async fn subscribe(
    Ctx { app, caller, client }: Ctx,
    SubscribeParams { scope, enabled }: SubscribeParams,
) -> Result<Done> {
    let watched = &app.contacts.shared.watch.0;
    if !enabled {
        let mut watched = watched.lock();
        let gone = watched.here.extract_if(.., |look| look.client == client && look.scope == scope);
        gone.for_each(|look| look.again.notify_one());
        return Ok(DONE);
    }
    let look =
        Look { id: RequestId::new().to_string(), client, is_agent: caller.is_agent(), scope, again: Arc::default() };
    let asking = asking(app, &look)?;
    {
        let mut watched = watched.lock();
        if let Some(before) = watched.here.iter().find(|before| before.client == client && before.scope == look.scope) {
            before.again.notify_one();
            return Ok(DONE);
        }
        watched.here.push(look.clone());
    }
    // One that is away is asked again.
    let _ = renew(app, &look, &asking, true).await;
    if let Err(lost) = self::asking(app, &look) {
        end(app, &look);
        return Err(lost);
    }
    tokio::spawn(follow(app, look, asking));
    Ok(DONE)
}

fn asking(app: &'static App, look: &Look) -> Result<Asking> {
    app.read(|view| Asking::open(view, app, look.is_agent, &look.scope))
}

async fn renew(app: &'static App, look: &Look, asking: &Asking, enabled: bool) -> Result<Until> {
    let wanted = Wanted { subscription_id: look.id.clone(), enabled, lease_ms: LEASE.as_millis() as u64 };
    queue::ask(app, asking, "subscribe", &wanted).await
}

/// Whether it was still there.
fn end(app: &App, look: &Look) -> bool {
    let mut watched = app.contacts.shared.watch.0.lock();
    let before = watched.here.len();
    watched.here.retain(|other| other.id != look.id);
    before != watched.here.len()
}

fn is_followed(app: &App, look: &Look) -> bool {
    app.contacts.shared.watch.0.lock().here.iter().any(|other| other.id == look.id)
}

/// Asks the other side again and again, until the client leaves or looks no longer.
async fn follow(app: &'static App, look: Look, mut asking: Asking) {
    let gone = app.hub.lock().departure(look.client);
    let work = async {
        loop {
            drop(timeout(RENEW, look.again.notified()).await);
            if !is_followed(app, &look) {
                return;
            }
            match self::asking(app, &look) {
                Ok(now) => asking = now,
                Err(_) => return deliver(app, &look, &EVERYTHING),
            }
            let _ = renew(app, &look, &asking, true).await;
        }
    };
    select! {
        () = gone => {}
        () = work => {}
    }
    end(app, &look);
    // By what holds now: the last that was asked may be of another consent.
    if let Ok(kept) = app.read(|view| get(view, &asking.kept.shared.id)) {
        let _ = renew(app, &look, &Asking { kept, who: asking.who }, false).await;
    }
}

/// Tells one client, if it may still look. The last it hears lets it forget what it was shown.
fn deliver(app: &'static App, look: &Look, kinds: &[Kind]) {
    let is_open = asking(app, look).is_ok();
    if !is_open && !end(app, look) {
        return;
    }
    let kinds = if is_open { kinds } else { &EVERYTHING }.to_vec();
    let event = Frame::event(&Changed { scope: look.scope.clone(), kinds });
    app.hub.lock().send(To::Client(look.client), event);
    if !is_open {
        look.again.notify_one();
    }
}

/// Something changed in one. Those who look hear it in a moment, with what else changes until then.
pub fn changed(tx: &mut Tx, kept: &Kept, kinds: &[Kind]) {
    let (id, kinds) = (kept.shared.id.clone(), kinds.to_vec());
    tx.then(move |app| news(app, id, &kinds));
}

fn news(app: &'static App, id: String, kinds: &[Kind]) {
    let mut watched = app.contacts.shared.watch.0.lock();
    let is_seen = watched.here.iter().any(|look| look.scope.shared_project_id == id)
        || watched.there.iter().any(|lease| lease.shared == id);
    if !is_seen {
        return;
    }
    let is_first = watched.news.is_empty();
    watched.news.entry(id).or_default().extend(kinds);
    if is_first {
        tokio::spawn(async move {
            sleep(TOGETHER).await;
            tell(app);
        });
    }
}

fn tell(app: &'static App) {
    let (news, here, there) = {
        let mut watched = app.contacts.shared.watch.0.lock();
        let now = Time::now();
        watched.there.retain(|lease| lease.until > now);
        let open = watched.there.iter().filter(|lease| !lease.is_over);
        let there: Vec<_> = open.map(|lease| (lease.id.clone(), lease.shared.clone())).collect();
        (std::mem::take(&mut watched.news), watched.here.clone(), there)
    };
    for (id, kinds) in news {
        let kinds: Vec<Kind> = kinds.into_iter().collect();
        here.iter().filter(|look| look.scope.shared_project_id == id).for_each(|look| deliver(app, look, &kinds));
        for (subscription, _) in there.iter().filter(|(_, shared)| *shared == id) {
            tokio::spawn(tell_there(app, id.clone(), subscription.clone(), kinds.clone()));
        }
    }
}

async fn tell_there(app: &'static App, id: String, subscription: String, kinds: Vec<Kind>) {
    let news = json_kinds(&kinds).map(|kinds| News { subscription_id: Some(subscription), kinds, job_ids: None });
    let told = async {
        let kept = app.read(|view| get(view, &id))?;
        queue::ask::<Done>(app, &Asking::owner(kept), "changed", &news?).await
    };
    if let Err(error @ Error::Internal(_)) = told.await {
        log!("contacts: a change of an association is not told: {error:?}");
    }
}

fn json_kinds(kinds: &[Kind]) -> Result<Vec<String>> {
    Ok(serde_json::from_value(serde_json::to_value(kinds)?)?)
}

/// A conversation is not what it was, for those who look at its project from elsewhere.
pub fn thread_changed(tx: &mut Tx, thread: &Thread) -> Result<()> {
    let is_quiet = {
        let watched = tx.app.contacts.shared.watch.0.lock();
        watched.here.is_empty() && watched.there.is_empty()
    };
    if let Some(project) = thread.project_id.filter(|_| !is_quiet) {
        of_project(tx, project)?.iter().for_each(|kept| changed(tx, kept, &[Kind::Threads]));
    }
    Ok(())
}

/// A contact is linked again: what its clients and those here look at may be another by now.
pub fn watch_again(app: &'static App, contact: &str) {
    let here = app.contacts.shared.watch.0.lock().here.clone();
    let is_theirs = |look: &&Look| {
        app.read(|view| get(view, &look.scope.shared_project_id)).is_ok_and(|kept| kept.contact == contact)
    };
    for look in here.iter().filter(is_theirs) {
        deliver(app, look, &EVERYTHING);
        look.again.notify_one();
    }
}

/// The other side wants to hear of changes, or no longer.
pub fn wanted(app: &'static App, asking: &Asking, wanted: &Wanted) -> Result<Until> {
    let Wanted { subscription_id: id, enabled, lease_ms } = wanted;
    let longest = LEASE.as_millis() as u64;
    if id.is_empty() || id.len() > 100 || !(1000..=longest).contains(lease_ms) {
        return Err(Error::Invalid("subscribe: expected enabled and leaseMs from 1000 to 60000".into()));
    }
    let now = Time::now();
    let mut watched = app.contacts.shared.watch.0.lock();
    watched.there.retain(|lease| lease.until > now);
    let (contact, shared) = (&asking.kept.contact, &asking.kept.shared.id);
    let before = watched.there.iter().position(|lease| lease.id == *id && lease.contact == *contact);
    if let Some(before) = before.map(|at| &watched.there[at]) {
        if before.is_over && *enabled {
            refuse!("subscriptionId: this subscription was closed");
        }
        if before.shared != *shared || before.source != asking.who {
            refuse!("subscriptionId: already bound to another source");
        }
    }
    let until = now + Duration::from_millis(*lease_ms);
    let lease = Lease {
        id: id.clone(),
        contact: contact.clone(),
        shared: shared.clone(),
        source: asking.who.clone(),
        until: if *enabled { until } else { now + ENDED },
        is_over: !enabled,
    };
    before.map(|at| watched.there.swap_remove(at));
    watched.there.push(lease);
    Ok(Until { expires_at: if *enabled { until } else { now } })
}

/// The other side says that something changed there, to a client here that looks.
pub fn heard(app: &'static App, asking: &Asking, news: News) -> Result<Done> {
    if news.subscription_id.is_none() {
        return work::heard(app, asking, news.job_ids.unwrap_or_default());
    }
    let known = |kind: String| serde_json::from_value::<Kind>(kind.into()).ok();
    let id = news.subscription_id.unwrap_or_default();
    let here = app.contacts.shared.watch.0.lock().here.clone();
    let mut looks = here.iter().filter(|look| look.id == id && look.scope.shared_project_id == asking.kept.shared.id);
    let Some(look) = looks.next() else { refuse!("subscriptionId: expected a live local subscription") };
    if news.kinds.len() > 4 {
        return Err(Error::Invalid("changed.kinds: expected threads, compute or access".into()));
    }
    deliver(app, look, &news.kinds.into_iter().filter_map(known).collect::<Vec<_>>());
    Ok(DONE)
}
