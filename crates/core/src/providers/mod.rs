//! Providers: the agents Boite can run, what their files say of them, and where this machine has them.
//!
//! The list is read as a whole, at the start and whenever something may have changed it. An agent at work keeps what
//! it was started with.

pub mod acp;
pub mod claude;
pub mod codex;
pub mod dsh;
mod file;
mod find;
pub mod installs;
mod loaded;
mod local;
pub mod models;
pub mod newest;
mod origin;
pub mod pi;
mod provider;
pub mod small;
pub mod updates;

use crate::{
    App,
    accounts::{self, linked},
    error::{Error, Result, log},
    logs::story,
    mochis, policy,
    router::{Ctx, Routes},
    shared::{Shared, Turnstile},
    store::Tx,
    turns,
};
use api::{
    AccountId, Json, ThreadId,
    installs::{Cancel, Install, Skip, Uninstall, Update, Updates},
    logs::Level,
    merge,
    policy::Fault,
    providers,
    threads::Thread,
};
pub use file::{AuthKind, Format, HookSource, Install as Archive, InstallFile, Login};
pub use find::behind;
use find::{Unsure, Version, Versions};
use host::task::spawn_blocking;
pub use installs::{Shelf, bring, names, tidy, unpack, unzip};
use loaded::Loaded;
use parking_lot::Mutex;
pub use provider::{Provider, is_on_host};
use providers::Listing;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    mem,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::{
    sync::{Notify, watch},
    task::JoinSet,
    time::timeout,
};

/// The agents a person turned on or off, by id.
pub const SWITCHES: &str = "providers";
const VERSIONS: &str = "programs";
/// How long a list waits for the programs that are asked for their versions.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Providers {
    now: Mutex<Arc<Loaded>>,
    /// Held while the files are read: of two readings, the last to start is the last to count.
    reading: Mutex<()>,
    /// Held by whoever asks an account's agent for its models.
    asking: Turnstile<AccountId>,
    /// The accounts whose agent last failed to list its models: when, and what it would have read them from.
    unread: Mutex<HashMap<AccountId, (Instant, String)>>,
    attempts: installs::Attempts,
    offers: installs::Offers,
    /// Held by whoever asks the publisher of an agent for its last release.
    publishers: Turnstile<String>,
    /// When the package manager of a folder last had the list of what there is.
    listed: Mutex<HashMap<PathBuf, Instant>>,
    checks: Shared<(), ()>,
    /// How many readings of versions are under way, and whether there was one since the core started.
    learning: watch::Sender<usize>,
    learned: AtomicBool,
    /// The list as the clients know it.
    told: Mutex<String>,
    /// The same as the log knows it.
    heard: Mutex<loaded::Heard>,
    /// What is being done about the updates of an agent, by its id.
    doing: Mutex<HashMap<String, updates::Doing>>,
    /// Rung when a turn or an agent is over, for the updates that wait for it.
    pub ended: Notify,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<providers::List, _>(|ctx, _| async move {
        installs::refresh(ctx.app);
        settle(ctx.app).await;
        Ok(listing(ctx.app))
    });
    routes.call::<providers::Reload, _>(|ctx, _| reloaded(ctx, ask_again));
    routes.call::<providers::SetEnabled, _>(|ctx, asked| {
        reloaded(ctx, move |tx| {
            let provider = tx.app.providers.get(&asked.provider_id)?;
            if asked.enabled {
                provider.allowed()?;
            }
            let mut switches: BTreeMap<String, bool> = tx.document(SWITCHES)?;
            switches.insert(asked.provider_id, asked.enabled);
            tx.put_document(SWITCHES, &switches)
        })
    });
    routes.call::<providers::AddLocal, _>(local::add);
    routes.call::<providers::RemoveLocal, _>(local::remove);
    routes.call::<providers::Probe, _>(models::probe);
    routes.call::<Install, _>(installs::install);
    routes.call::<Cancel, _>(|ctx, asked| async move { installs::cancel(ctx.app, &asked) });
    routes.call::<Uninstall, _>(installs::uninstall);
    routes.call::<Updates, _>(updates::updates);
    routes.call::<Update, _>(updates::update);
    routes.write::<Skip>(updates::skip);
}

/// Makes a change and reads the files again. Whoever asked has the programs that are right only in a certain version too.
async fn reloaded(ctx: Ctx, change: impl FnOnce(&mut Tx) -> Result<()> + Send + 'static) -> Result<Listing> {
    let app = ctx.app;
    spawn_blocking(move || {
        app.write(change)?;
        reload(app)
    })
    .await??;
    settle(app).await;
    app.write(go_on)?;
    Ok(listing(app))
}

/// The mochis whose agent is back go on.
fn go_on(tx: &mut Tx) -> Result<()> {
    tx.mochis_changed();
    mochis::consider_all(tx)
}

/// The same for a core that starts, once it knows the versions that it had to ask for. It may know them by now, and have
/// looked at a mochi before it did.
pub fn once_known(app: &'static App) {
    if !app.providers.learned.load(Relaxed) {
        return;
    }
    let mut learning = app.providers.learning.subscribe();
    host::task::spawn(async move {
        let _ = learning.wait_for(|under_way| *under_way == 0).await;
        if let Err(error) = app.write(go_on) {
            log!("the mochis of the agents that are known now: {error:?}");
        }
    });
}

/// Waits until every program that was asked for its version has answered: an agent may be there or not by what one
/// says. One that hangs holds nobody for long, and the list that has it follows.
async fn settle(app: &App) {
    let mut learning = app.providers.learning.subscribe();
    let _ = timeout(PATIENCE, learning.wait_for(|under_way| *under_way == 0)).await;
}

/// Waits for the version of a program when it decides whether the agent of a conversation is there: a core that has just
/// started does not know it yet, and would say that it is not installed.
pub async fn known(app: &'static App, id: ThreadId) -> Result<()> {
    let provider = app.read(|view| match turns::running(view, id)? {
        Some(turn) => Ok(Some(turn.execution.provider_id)),
        None => Ok(view.find::<Thread>(id)?.map(|thread| thread.provider_id)),
    })?;
    let provider = provider.and_then(|id| app.providers.get(&id).ok());
    if provider.is_some_and(|provider| provider.found.unsure.is_some()) {
        settle(app).await;
    }
    Ok(())
}

pub fn start(app: &'static App) -> Result<()> {
    app.write(ask_again)?;
    reload(app)
}

/// Has the programs that would not say their version asked once more. What was missing then, such as the Node of a
/// script, may be here now, and their files are the same.
fn ask_again(tx: &mut Tx) -> Result<()> {
    let mut versions: Versions = tx.document(VERSIONS)?;
    let silent = versions.extract_if(.., |_, version| version.text.is_none()).count();
    if silent == 0 { Ok(()) } else { tx.put_document(VERSIONS, &versions) }
}

/// Reads every file and looks for every agent, and gives a login to those that have none yet.
pub fn reload(app: &'static App) -> Result<()> {
    let unsure = read_again(app)?;
    if unsure.is_empty() {
        hear(app);
        return Ok(());
    }
    app.providers.learned.store(true, Relaxed);
    app.providers.learning.send_modify(|under_way| *under_way += 1);
    host::task::spawn(async move {
        if let Err(error) = learn(app, unsure).await {
            log!("versions of the agents: {error:?}");
        }
        app.providers.learning.send_modify(|under_way| *under_way -= 1);
        hear(app);
    });
    Ok(())
}

/// Has the log say what changed, once every program has said its version.
fn hear(app: &App) {
    if *app.providers.learning.borrow() == 0 {
        let now = app.providers.now.lock().clone();
        app.providers.heard.lock().tell(&now);
    }
}

/// The same as [`reload`], and gives the programs to ask for their versions.
fn read_again(app: &'static App) -> Result<Vec<Unsure>> {
    let reading = app.providers.reading.lock();
    let (switches, versions, linked) =
        app.read(|view| Ok((view.document(SWITCHES)?, view.document(VERSIONS)?, linked::program(view)?)))?;
    let now = Arc::new(Loaded::read(app, &switches, &versions, linked.as_ref()));
    let before = mem::replace(&mut *app.providers.now.lock(), now.clone());
    drop(reading);
    app.write(|tx| {
        // One may be signed in already: a client that hears of an agent before its account asks for a sign-in.
        accounts::seed(tx)?;
        tell(tx)?;
        models::drop_changed(tx, &before.all, &now.all)?;
        for provider in now.all.iter().filter(|provider| provider.is_on().is_err()) {
            turns::let_go(tx, "providerId", &provider.id)?;
        }
        // An update that waits may be for a program that is another one now.
        tx.then(|app| app.providers.ended.notify_waiters());
        Ok(())
    })?;
    Ok(app.providers.unsure())
}

/// Asks programs for their versions, and reads the files again with what they said. When one is not the right one, that
/// can name another program to ask.
async fn learn(app: &'static App, mut unsure: Vec<Unsure>) -> Result<()> {
    let mut asked = BTreeSet::new();
    loop {
        // One that did not answer is asked again another time.
        unsure.retain(|(program, _)| asked.insert(program.shown().to_string()));
        if unsure.is_empty() {
            return Ok(());
        }
        let said = unsure.into_iter().map(find::ask).collect::<JoinSet<_>>().join_all().await;
        let (said, failed): (Vec<_>, Vec<_>) = said.into_iter().partition(Result::is_ok);
        for why in failed.into_iter().filter_map(Result::err) {
            story::told(Level::Warn, "providers", "provider.version-failed", why, Value::Null);
        }
        let again = move || {
            keep(app, said.into_iter().flatten().collect())?;
            read_again(app)
        };
        unsure = spawn_blocking(again).await??;
    }
}

/// Keeps what programs said of their versions, and reads the files again with that.
async fn remember(app: &'static App, said: Vec<(String, Version)>) -> Result<()> {
    spawn_blocking(move || {
        keep(app, said)?;
        reload(app)
    })
    .await?
}

fn keep(app: &'static App, said: Vec<(String, Version)>) -> Result<()> {
    app.write(|tx| {
        let mut versions: Versions = tx.document(VERSIONS)?;
        versions.extend(said);
        tx.put_document(VERSIONS, &versions)
    })
}

impl Providers {
    pub fn get(&self, id: &str) -> Result<Arc<Provider>> {
        let known = self.now.lock().all.iter().find(|provider| provider.id == id).cloned();
        known.ok_or_else(|| Error::missing("provider", id))
    }

    pub fn all(&self) -> Vec<Arc<Provider>> {
        self.now.lock().all.clone()
    }

    /// What is wrong with each file that describes none.
    pub fn rejected(&self) -> Vec<Fault> {
        self.now.lock().rejected.clone()
    }

    /// The programs that are the right ones only in a certain version, which nobody knows yet. Nothing of an agent that
    /// is turned off is started, not even for that.
    fn unsure(&self) -> Vec<Unsure> {
        let all = self.all();
        let on = all.iter().filter(|provider| provider.is_on().is_ok());
        on.filter_map(|provider| provider.found.unsure.clone()).collect()
    }

    /// Those a conversation can start with.
    pub fn available(&self) -> Vec<Arc<Provider>> {
        self.all().into_iter().filter(|provider| provider.runnable().is_ok()).collect()
    }
}

/// Every agent as the clients see it, and how far its release is.
fn listing(app: &App) -> Listing {
    let (now, rules) = (app.providers.now.lock().clone(), policy::read());
    let shown = now.all.iter().map(|provider| {
        let block = rules.agent(&provider.id).map(|rule| rules.block(rule));
        let mut here = json!({
            "install": installs::state(app, provider),
            "enabled": provider.enabled && block.is_none(),
        });
        if let Some(block) = block {
            here["policy"] = json!(block);
        }
        Json::trusted(merge(provider.shown.text(), &here.to_string()))
    });
    Listing { loaded: shown.collect(), rejected: now.rejected.clone() }
}

/// Has the clients hear of the list, if there is another one than they know. A client that hears of one reads its models
/// again, so it hears of none that is the same.
fn tell(tx: &mut Tx) -> Result<()> {
    let listing = listing(tx.app);
    let text = serde_json::to_string(&listing)?;
    if mem::replace(&mut *tx.app.providers.told.lock(), text.clone()) != text {
        tx.emit(&providers::Updated(listing));
    }
    Ok(())
}
