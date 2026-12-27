//! The browser of each conversation: which tabs are its own, who may act in them, and who is told. The [`browser`]
//! crate drives the Chrome behind them.
//!
//! There is one Chrome for a profile, which keeps the sign-ins of all its tabs. It starts with the first of them and
//! ends a while after the last. It is a child of this core and ends with it: the pipe it is driven by closes.

mod boiteos;
mod chromes;
mod commands;
mod downloads;
mod guard;
mod host;
mod kinds;
mod limits;
mod pages;
mod passkeys;
mod presses;
mod profiles;
mod queue;
mod recipes;
mod script;
mod streams;
mod tabs;
mod takes;
mod viewers;

pub use boiteos::learn;
pub use downloads::download_name;
pub use streams::upgrade;

use crate::{
    App, Caller,
    error::{Error, Result, log, refuse},
    router::{Ctx, Routes},
    server::machine_name,
    store::Tx,
};
use api::{
    Audience, ThreadId,
    browser::{
        Action, BoiteosThread, Command, CommandParams, HostAttach, HostDetach, HostReply, ImportCookies, PasskeyCancel,
        Reply, Status, Tabs,
    },
    questions::OpenPage,
    threads::{Thread, ThreadParams},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    task::{Context, Poll, Waker},
};
use tabs::Conversation;

pub fn routes(routes: &mut Routes) {
    routes.call::<Command, _>(|ctx, asked| in_turn(command(ctx, asked)));
    routes.call::<Status, _>(status);
    routes.call::<OpenPage, _>(pages::open);
    routes.call::<ImportCookies, _>(profiles::import);
    routes.call::<PasskeyCancel, _>(passkeys::cancel);
    routes.call::<HostAttach, _>(host::attach);
    routes.call::<HostDetach, _>(host::detach);
    routes.call::<HostReply, _>(|ctx, said| in_turn(host::reply(ctx, said)));
    viewers::routes(routes);
}

/// Does the work of a call until its first wait in the call's own turn, so that what a client says first counts first.
/// The rest runs beside the calls after it.
fn in_turn<T>(work: impl Future<Output = T>) -> impl Future<Output = T> {
    let mut work = Box::pin(work);
    let begun = work.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    async move {
        match begun {
            Poll::Ready(done) => done,
            Poll::Pending => work.await,
        }
    }
}

#[derive(Default)]
pub struct Browsers {
    chromes: chromes::Chromes,
    host: host::Host,
    of: Mutex<HashMap<ThreadId, Conversation>>,
    /// Where the agents run that said so.
    boxes: Mutex<HashMap<ThreadId, BoiteosThread>>,
    downloads: downloads::Downloads,
    /// Whether what an earlier core left was looked for.
    is_pruned: AtomicBool,
    tickets: Mutex<Vec<streams::Ticket>>,
    viewers: Mutex<viewers::Viewers>,
    presses: Mutex<presses::Presses>,
    /// What the program that started last says it is.
    brand: Mutex<Option<(PathBuf, ::browser::Named)>>,
}

async fn status(Ctx { app, client, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Tabs> {
    app.read(|view| view.get::<Thread>(thread_id).map(drop))?;
    if !app.hub.lock().watches(client, Audience::Watchers(thread_id)) {
        refuse!({ "field": "threadId" }, "subscribe to the active conversation before watching its browser");
    }
    let (live, tabs) = app.tabs(thread_id);
    let found = || ::browser::find().err().map(|error| format!("{error:#}"));
    let reason = if app.browsers.host.is_attached() { None } else { found() };
    Ok(Tabs { live, tabs, available: reason.is_none(), reason })
}

/// Opens a page in a tab of its own, and brings it before whoever looks at the conversation.
pub async fn show(ctx: Ctx, thread_id: ThreadId, url: String) -> Result<()> {
    let action = Action::Open { url, profile: None, reuse: false, manual: false };
    let open = CommandParams { thread_id, tab_id: None, script: None, action, boiteos: None };
    let tab_id = command(ctx, open).await?.tab_id;
    let show = CommandParams { thread_id, tab_id, script: None, action: Action::Show, boiteos: None };
    command(ctx, show).await.map(drop)
}

async fn command(ctx: Ctx, asked: CommandParams) -> Result<Reply> {
    guard::plain(run(ctx, asked).await)
}

/// Answers what only reads what is known, and lines up what is done in the browser.
async fn run(Ctx { app, caller, client }: Ctx, asked: CommandParams) -> Result<Reply> {
    let CommandParams { thread_id, tab_id, script, mut action, boiteos } = asked;
    living(app, thread_id)?;
    learn(app, caller, thread_id, boiteos);
    limits::check(&action)?;
    boiteos::aim(app, thread_id, &mut action);
    if !tab_id.as_deref().is_none_or(limits::is_tab) {
        refuse!("browser tabId must come from browser status or open");
    }
    if matches!(action, Action::ProfileSwitch { .. }) && !caller.may(api::OWNER) {
        refuse!(
            { "method": "browser.command", "principal": caller.principal() },
            "changing an open browser tab\u{2019}s profile is for the owner only"
        );
    }
    // Only a person has the word of a person.
    if let (Action::Close { manual } | Action::Open { manual, .. }, Caller::Agent(_)) = (&mut action, caller) {
        *manual = false;
    }
    let value = match action {
        Action::Status => app.browser_status(thread_id),
        Action::Profiles => profiles::list(app)?,
        Action::Downloads => downloads::run(app, thread_id, action).await?,
        Action::Recipes | Action::RecipeGet { .. } => recipes::run(app, action)?,
        Action::Script(asked) => script::run(app, client, thread_id, asked).await?,
        Action::Passkey { decision, request_id, passkeys } => {
            return passkeys::run(app, thread_id, decision, request_id, passkeys.unwrap_or_default()).await;
        }
        action => {
            let films = matches!(action, Action::RecordingStart { .. }) && !caller.is_agent();
            let reply = queue::run(app, client, thread_id, (tab_id, script), action).await?;
            if let Some(tab) = reply.tab_id.as_ref().filter(|_| films) {
                app.browsers.edit(thread_id, tab, |held| held.stays = true);
            }
            return Ok(reply);
        }
    };
    Ok(Reply { value: Some(value), ..Reply::default() })
}

impl App {
    /// What an agent is told of its browser.
    fn browser_status(&'static self, thread: ThreadId) -> Value {
        let hosted = self.browsers.host.is_attached();
        let mut told = json!({ "hosted": hosted, "machine": machine_name(), "tabs": self.tabs(thread).1 });
        match ::browser::find() {
            _ if hosted => told["available"] = true.into(),
            Ok(path) => {
                told["available"] = true.into();
                told["browser"] = json!({ "path": path });
                if let Some((_, (name, version, vendor))) =
                    self.browsers.brand.lock().as_ref().filter(|(of, _)| *of == path)
                {
                    told["browser"] = json!({ "path": path, "name": name, "version": version, "vendor": vendor });
                }
            }
            Err(reason) => (told["available"], told["reason"]) = (false.into(), format!("{reason:#}").into()),
        }
        let running = self.browsers.of.lock().get(&thread).and_then(|of| of.running.clone());
        if let Some(running) = running {
            told["blocking"] = json!(running.told());
        }
        told
    }
}

/// A conversation that is put away has no browser.
fn living(app: &'static App, thread: ThreadId) -> Result<()> {
    if app.read(|view| view.get::<Thread>(thread))?.archived {
        refuse!("the agent browser needs an active conversation");
    }
    Ok(())
}

/// Why an action is refused before it begins, as a command line says it without asking.
pub fn refusal(action: &Action) -> Option<String> {
    limits::check(action).err().map(|error| error.problem().message)
}

/// What the browser could not do is for the agent to read, in the words of the browser.
fn failed(error: anyhow::Error) -> Error {
    Error::Refused(format!("{error:#}"))
}

/// The agent comes back to its tabs: they are awake by then.
pub fn turn_begins(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        for held in app.browsers.all_of(thread) {
            ::host::task::spawn(async move { held.tab.wake().await });
        }
    });
}

/// The turn that ran is over.
pub fn turn_ends(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| takes::turn_ends(app, thread));
}

/// Gives back the memory of a tab that nobody uses, and says whether there was one: it loses nothing that a person would
/// miss, since it loads again.
pub async fn gives_memory(app: &'static App) -> bool {
    let Some(family) = app.browsers.sleeping() else { return false };
    log!("this machine is short of memory: a browser tab that nobody uses was put away until it is needed");
    for tab in family {
        tab.unload().await;
    }
    true
}

/// The person has other profiles than before.
pub fn settled(tx: &mut Tx) {
    tx.then(prune);
}

fn prune(app: &'static App) {
    app.browsers.is_pruned.store(true, Relaxed);
    ::host::task::spawn(async move {
        if let Err(error) = profiles::prune(app).await {
            log!("browser profile cleanup failed: {error:?}");
        }
    });
}

/// Closes the tabs of a conversation that is put away.
pub fn close_all(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        app.forget_downloads_of(thread);
        app.browsers.boxes.lock().remove(&thread);
        let Some(gone) = app.browsers.of.lock().remove(&thread) else { return };
        ::host::task::spawn(async move {
            for held in gone.tabs {
                app.keep_sign_ins(&held.profile).await;
                held.tab.close().await;
            }
            app.tabs_changed(thread, false);
        });
    });
}

/// Ends every Chrome and lets each write its profile down first.
pub async fn stop(app: &'static App) {
    app.end_all().await;
}
