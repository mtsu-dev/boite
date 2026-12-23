//! The browser of each conversation: which tabs are its own, who may act in them, and who is told. The [`browser`]
//! crate drives the Chrome behind them.
//!
//! There is one Chrome for a profile, which keeps the sign-ins of all its tabs. It starts with the first of them and
//! ends a while after the last. It is a child of this core and ends with it: the pipe it is driven by closes.

mod chromes;
mod downloads;
mod google;
mod kinds;
mod limits;
mod pages;
mod profiles;
mod viewers;

pub use viewers::upgrade;

use crate::{
    App, Caller,
    error::{Error, Result, refuse},
    router::{Ctx, Routes},
    store::Tx,
    token,
};
use ::browser::Tab;
use api::{
    Audience, QuestionId, ThreadId,
    browser::{self, Action, Changed, Command, CommandParams, Reply, Script, Status, Tabs},
    questions::OpenPage,
    threads::{Thread, ThreadParams},
};
use parking_lot::Mutex;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

const TABS: usize = 8;
/// What a page can take of an agent's time in one command.
const DEADLINE: Duration = Duration::from_secs(60);
/// How long a script of an agent is listened to before the command line asks again.
const LISTENS: Duration = Duration::from_secs(20);

pub fn routes(routes: &mut Routes) {
    routes.call::<Command, _>(command);
    routes.call::<Status, _>(status);
    routes.call::<OpenPage, _>(pages::open);
    viewers::routes(routes);
}

#[derive(Default)]
pub struct Browsers {
    chromes: chromes::Chromes,
    of: Mutex<HashMap<ThreadId, Conversation>>,
    downloads: downloads::Downloads,
    tickets: Mutex<Vec<viewers::Ticket>>,
}

#[derive(Default)]
struct Conversation {
    tabs: Vec<Held>,
    active: Option<String>,
    /// The page a script of the agent runs in, which nobody sees.
    script: Option<Arc<Tab>>,
    /// One command after the other, as they came.
    turn: Arc<tokio::sync::Mutex<()>>,
}

/// A tab of a conversation, by the name clients call it.
#[derive(Clone)]
struct Held {
    name: String,
    profile: String,
    tab: Arc<Tab>,
    /// When a person last acted in it.
    used: Option<Instant>,
    /// The question that a person opened it from.
    question: Option<QuestionId>,
}

impl Conversation {
    fn find(&self, name: Option<&str>) -> Result<Held> {
        let Some(name) = name.or(self.active.as_deref()) else {
            refuse!("This conversation has no browser tab; open one with boite browser open <url>.")
        };
        let found = self.tabs.iter().find(|held| held.name == name);
        found.cloned().ok_or_else(|| Error::Refused(format!("This conversation has no tab {name}; it may be closed.")))
    }

    fn add(&mut self, profile: &str, tab: Arc<Tab>) -> Held {
        let name = format!("browser:{}", token::id::<8>(""));
        let held = Held { name: name.clone(), profile: profile.into(), tab, used: None, question: None };
        self.active = Some(name);
        self.tabs.push(held.clone());
        held
    }

    fn remove(&mut self, tab: &Tab) -> bool {
        let before = self.tabs.len();
        self.tabs.retain(|held| held.tab.id != tab.id);
        if !self.tabs.iter().any(|held| Some(&held.name) == self.active.as_ref()) {
            self.active = self.tabs.last().map(|held| held.name.clone());
        }
        self.tabs.len() < before
    }
}

impl App {
    /// The tabs of a conversation as its clients are shown them.
    fn tabs(&'static self, thread: ThreadId) -> (bool, Vec<browser::Tab>) {
        let names = profiles::names(self);
        let of = self.browsers.of.lock();
        let Some(conversation) = of.get(&thread) else { return (false, vec![]) };
        let told = |held: &Held| {
            let page = held.tab.page();
            browser::Tab {
                tab_id: held.name.clone(),
                url: page.url.clone(),
                title: page.title.clone(),
                profile: held.profile.clone(),
                profile_name: names.get(&held.profile).cloned(),
                active: conversation.active.as_ref() == Some(&held.name),
                health: Some(page.health()),
            }
        };
        (!conversation.tabs.is_empty(), conversation.tabs.iter().map(told).collect())
    }

    /// Tells whoever has the conversation open what became of its tabs.
    fn tabs_changed(&'static self, thread_id: ThreadId, show: bool) {
        let (live, tabs) = self.tabs(thread_id);
        self.hub.lock().emit(&Changed { thread_id, live, tabs, show });
    }
}

async fn status(Ctx { app, client, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Tabs> {
    app.read(|view| view.get::<Thread>(thread_id).map(drop))?;
    if !app.hub.lock().watches(client, Audience::Watchers(thread_id)) {
        refuse!({ "field": "threadId" }, "Open the conversation first: its browser shows to those who look at it.");
    }
    let (live, tabs) = app.tabs(thread_id);
    let reason = ::browser::find().err().map(|error| format!("{error:#}"));
    Ok(Tabs { live, tabs, available: reason.is_none(), reason })
}

/// Opens a page in a tab of its own, and brings it before whoever looks at the conversation.
pub async fn show(ctx: Ctx, thread_id: ThreadId, url: String) -> Result<()> {
    let action = Action::Open { url, profile: None, reuse: false };
    let tab_id = command(ctx, CommandParams { thread_id, tab_id: None, action }).await?.tab_id;
    command(ctx, CommandParams { thread_id, tab_id, action: Action::Show }).await.map(drop)
}

async fn command(
    Ctx { app, caller, .. }: Ctx,
    CommandParams { thread_id, tab_id, mut action }: CommandParams,
) -> Result<Reply> {
    living(app, thread_id)?;
    if let (Action::Close { manual }, Caller::Agent(_)) = (&mut action, caller) {
        *manual = false;
    }
    limits::check(&action)?;
    let value = match action {
        Action::Status => {
            let (live, tabs) = app.tabs(thread_id);
            let program =
                ::browser::find().map(|path| path.display().to_string()).map_err(|error| format!("{error:#}"));
            json!({ "live": live, "tabs": tabs, "browser": { "path": program.as_ref().ok(), "reason": program.as_ref().err() } })
        }
        Action::Profiles => profiles::list(app)?,
        Action::ProfileAdd { name } => profiles::add(app, name)?,
        Action::Script(asked) => script(app, thread_id, asked).await?,
        action @ (Action::Downloads
        | Action::DownloadWait { .. }
        | Action::DownloadRead { .. }
        | Action::DownloadDiscard { .. }) => downloads::run(app, thread_id, action).await?,
        action => {
            let turn = app.browsers.of.lock().entry(thread_id).or_default().turn.clone();
            let _turn = turn.lock_owned().await;
            let before: Vec<_> = app.downloads_of(thread_id).into_iter().map(|download| download.id).collect();
            let Ok(done) = timeout(DEADLINE, run(app, thread_id, tab_id.as_deref(), &action)).await else {
                refuse!("The page did not answer within {} s; close the tab if it never does.", DEADLINE.as_secs())
            };
            let mut downloads = app.downloads_of(thread_id);
            downloads.retain(|download| !before.contains(&download.id));
            let done = Reply { downloads, ..done? };
            return if matches!(action, Action::Screenshot) { Ok(done) } else { google::without_client(done) };
        }
    };
    Ok(Reply { value: Some(value), ..Reply::default() })
}

/// A conversation that is put away has no browser.
fn living(app: &'static App, thread: ThreadId) -> Result<()> {
    if app.read(|view| view.get::<Thread>(thread))?.archived {
        refuse!("This conversation is put away; its browser is closed.");
    }
    Ok(())
}

/// What the browser could not do is for the agent to read, in the words of the browser.
fn failed(error: anyhow::Error) -> Error {
    Error::Refused(google::masked(&format!("{error:#}")))
}

async fn run(app: &'static App, thread: ThreadId, tab: Option<&str>, action: &Action) -> Result<Reply> {
    let held = match action {
        Action::Open { profile, reuse, .. } => {
            let profile = profile.as_deref().map(|profile| profiles::find(app, profile)).transpose()?;
            let active = if *reuse && profile.is_none() { app.browsers.held(thread, tab).ok() } else { None };
            match active {
                Some(held) => held,
                None => open(app, thread, &profile.map_or_else(|| profiles::default(app), Ok)?).await?,
            }
        }
        _ => app.browsers.held(thread, tab)?,
    };
    viewers::yields(&held, action)?;
    if matches!(action, Action::Screenshot) && google::is_console(&held.tab.page().url) {
        refuse!(
            "Screenshots of the Google Cloud console are off, as they can show an OAuth client secret; read the page with boite browser snapshot."
        );
    }
    // The one named last is the one meant when none is.
    let was = app.browsers.of.lock().get_mut(&thread).and_then(|of| of.active.replace(held.name.clone()));
    let reply = match action {
        Action::Close { .. } => {
            held.tab.close().await;
            app.browsers.of.lock().get_mut(&thread).map(|of| of.remove(&held.tab));
            app.tabs_changed(thread, false);
            return Ok(Reply { tab_id: Some(held.name), ..Reply::default() });
        }
        Action::Activate => Reply::default(),
        Action::Show => {
            app.tabs_changed(thread, true);
            Reply::default()
        }
        action => {
            let done = ::browser::act(&held.tab, action).await;
            if done.is_err() && matches!(action, Action::Open { .. }) && held.tab.is_nowhere() {
                held.tab.close().await;
            }
            done.map_err(failed)?
        }
    };
    if was.as_ref() != Some(&held.name) {
        app.tabs_changed(thread, false);
    }
    let page = held.tab.page();
    Ok(Reply {
        tab_id: Some(held.name.clone()),
        profile: Some(held.profile.clone()),
        url: Some(page.url.clone()),
        title: Some(page.title.clone()),
        ..reply
    })
}

/// A new tab of a conversation, on no page yet.
async fn open(app: &'static App, thread: ThreadId, profile: &str) -> Result<Held> {
    let full = |of: &Conversation| of.tabs.len() >= TABS;
    if app.browsers.of.lock().get(&thread).is_some_and(full) {
        refuse!("This conversation has {TABS} browser tabs already; close one first.");
    }
    let tab = app.chrome(profile).await?.open().await.map_err(failed)?;
    app.lull(thread, tab.clone());
    Ok(app.browsers.of.lock().entry(thread).or_default().add(profile, tab))
}

impl Browsers {
    fn held(&self, thread: ThreadId, tab: Option<&str>) -> Result<Held> {
        self.of.lock().entry(thread).or_default().find(tab)
    }

    /// A person acts in this tab.
    fn used(&self, thread: ThreadId, held: &Held) {
        let mut of = self.of.lock();
        let tabs = of.get_mut(&thread).into_iter().flat_map(|of| &mut of.tabs);
        tabs.filter(|known| known.name == held.name).for_each(|known| known.used = Some(Instant::now()));
    }

    /// The conversation a tab is of.
    fn owner(&self, tab: &Tab) -> Option<ThreadId> {
        let of = self.of.lock();
        of.iter().find(|(_, of)| of.tabs.iter().any(|held| held.tab.id == tab.id)).map(|(thread, _)| *thread)
    }
}

/// Runs a script of the agent in a page of its own, which reaches nothing but what it is answered. The command line
/// brings what the script needs, performs what it asks, and asks what comes next until it is over.
async fn script(app: &'static App, thread: ThreadId, Script { start, answers }: Script) -> Result<serde_json::Value> {
    if let Some(start) = start {
        let page = app.chrome(&profiles::default(app)?).await?.open().await.map_err(failed)?;
        let before = app.browsers.of.lock().entry(thread).or_default().script.replace(page.clone());
        if let Some(before) = before {
            before.close().await;
        }
        page.evaluate::<serde_json::Value>(&start).await.map_err(failed)?;
    }
    let page = app.browsers.of.lock().get(&thread).and_then(|of| of.script.clone());
    let Some(page) = page else { refuse!("No script runs in this conversation.") };
    let next = format!("next({}, {})", json!(answers), LISTENS.as_millis());
    let next: serde_json::Value = page.evaluate(&next).await.map_err(failed)?;
    if next["over"] == true {
        if let Some(of) = app.browsers.of.lock().get_mut(&thread) {
            of.script = None;
        }
        page.close().await;
    }
    Ok(next)
}

/// Closes the tabs of a conversation that is put away.
pub fn close_all(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        app.forget_downloads_of(thread);
        let Some(gone) = app.browsers.of.lock().remove(&thread) else { return };
        tokio::spawn(async move {
            for tab in gone.tabs.into_iter().map(|held| held.tab).chain(gone.script) {
                tab.close().await;
            }
            app.tabs_changed(thread, false);
        });
    });
}

/// Ends every Chrome and lets each write its profile down first.
pub async fn stop(app: &'static App) {
    app.end_all().await;
}
