//! OpenAI's Codex Computer Use, which its owner may have drive the programs of this machine in place of
//! `agent-desktop`. Boite runs no model in it: an agent chooses every action, and each command is one.
//!
//! Each conversation has a [broker](broker) of its own from its first command on, which [one task](acting) works. It
//! ends with the desktop of the conversation, and with the setting. The first action in a program waits for a person to
//! allow it on a card, whatever the permissions of the conversation are: these are the programs of that person.

mod acting;
mod answers;
mod broker;
mod codex;
mod sky;

use super::active;
use crate::{
    App,
    attachments::in_background,
    error::{Result, log, refuse},
    policy,
    router::Ctx,
    settings::settings,
    shared::Turnstile,
};
use acting::{Call, Order};
use api::{
    ThreadId, Time,
    desktop::computer::{self, Did, Params, Support, System},
    policy::Rule,
};
use host::computer::{Found, Parts, find, watched};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    env, fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};
use tokio::{
    sync::{mpsc::UnboundedSender, oneshot},
    time::{Instant, timeout},
};

/// How long it is believed that nothing changed. The store tells nobody when it installs.
const FRESH: Duration = Duration::from_secs(10 * 60);
/// How long the core waits for what still acts before it ends itself.
const GOODBYE: Duration = Duration::from_secs(5);

const OFF: &str = "Codex Computer Use is off: the owner turns it on in Settings > Experiments, or an agent asks with \
                   `boite settings request codexComputerUse true --why \"...\"`";
pub const FORBIDDEN: &str = "the policy of your organization turns it off, rule agentDesktop";

#[derive(Default)]
pub struct Computer {
    looked: tokio::sync::Mutex<Option<Looked>>,
    acting: Mutex<HashMap<ThreadId, Session>>,
    /// One broker at a time for each conversation: the next waits until the last is gone.
    alone: Turnstile<ThreadId>,
}

/// What was found on this machine, and what it was found by.
struct Looked {
    at: Instant,
    files: Vec<(PathBuf, Option<SystemTime>)>,
    found: Result<Found, String>,
}

/// The task that acts for a conversation.
struct Session {
    orders: UnboundedSender<Order>,
    acting: Option<computer::Acting>,
}

/// Whether its owner wants it here.
fn is_on(app: &'static App) -> Result<bool> {
    app.read(|view| Ok(settings(view)?.codex_computer_use))
}

/// What is on this machine, or why it cannot be used.
async fn look(app: &App) -> Result<Found, String> {
    if policy::forbids(Rule::AgentDesktop) {
        return Err(FORBIDDEN.into());
    }
    // A test brings one of its own, for OpenAI signs none for it.
    if let Some(found) = env::var("BOITE_COMPUTER_USE").ok().filter(|_| cfg!(debug_assertions)) {
        return serde_json::from_str(&found).map_err(|error| error.to_string());
    }
    let dated = |files: Vec<PathBuf>| {
        let at = |file: &PathBuf| fs::metadata(file).and_then(|about| about.modified()).ok();
        files.into_iter().map(|file| (at(&file), file)).map(|(at, file)| (file, at)).collect::<Vec<_>>()
    };
    let mut looked = app.desktops.computer.looked.lock().await;
    let mut files = dated(watched());
    if let Some(Looked { at, files: before, found }) = &*looked {
        if let Ok(found) = found {
            files.extend(dated(found.parts.files().map(Clone::clone).into()));
        }
        if at.elapsed() < FRESH && *before == files {
            return found.clone();
        }
        files.truncate(watched().len());
    }
    let found = find().await;
    if let Ok(found) = &found {
        files.extend(dated(found.parts.files().map(Clone::clone).into()));
    }
    *looked = Some(Looked { at: Instant::now(), files, found: found.clone() });
    found
}

/// The system it acts on, while its owner wants it and it is on this machine.
pub async fn acts_here(app: &'static App) -> Result<Option<System>> {
    if !is_on(app)? {
        return Ok(None);
    }
    Ok(look(app).await.ok().map(|found| system(&found)))
}

fn system(found: &Found) -> System {
    match found.parts {
        Parts::Macos { .. } => System::Macos,
        Parts::Windows { .. } => System::Windows,
    }
}

/// What a conversation is told of it, while its setting is on.
pub async fn status(app: &'static App, thread: ThreadId) -> Result<Option<computer::Status>> {
    if !is_on(app)? {
        return Ok(None);
    }
    let support = match look(app).await {
        Ok(found) => {
            let platform = Some(system(&found));
            Support { available: true, platform, version: Some(found.version), reason: None }
        }
        Err(why) => Support { available: false, platform: None, version: None, reason: Some(why) },
    };
    let broker = app.desktops.computer.acting.lock().get(&thread).and_then(|session| session.acting);
    Ok(Some(computer::Status { support, broker }))
}

/// Refuses while its owner does not want it, or may not.
fn check(app: &'static App) -> Result<()> {
    if !is_on(app)? {
        refuse!("{OFF}");
    }
    if policy::forbids(Rule::AgentDesktop) {
        refuse!("no Codex Computer Use: {FORBIDDEN}");
    }
    Ok(())
}

pub async fn call(Ctx { app, .. }: Ctx, Params { thread_id, tool, arguments }: Params) -> Result<Did> {
    app.read(|view| active(view, thread_id))?;
    check(app)?;
    let (answer, answered) = oneshot::channel();
    let mut order = Order::Call(Call { tool, arguments, answer });
    let computer = &app.desktops.computer;
    {
        let mut acting = computer.acting.lock();
        if let Some(session) = acting.get(&thread_id) {
            match session.orders.send(order) {
                Ok(()) => order = Order::Rest,
                // It is over, and only its place is still there.
                Err(back) => order = back.0,
            }
        }
        if let Order::Call(_) = order {
            let orders = acting::start(app, thread_id);
            let _ = orders.send(order);
            acting.insert(thread_id, Session { orders, acting: None });
        }
    }
    let Ok(did) = answered.await else { refuse!("{}", acting::STOPPED) };
    did
}

/// A broker of a conversation did `calls` commands since it started.
fn acts(app: &App, thread: ThreadId, started_at: Time, calls: u64, orders: &UnboundedSender<Order>) {
    if let Some(session) = app.desktops.computer.acting.lock().get_mut(&thread)
        && session.orders.same_channel(orders)
    {
        session.acting = Some(computer::Acting { started_at, calls });
    }
}

/// The turn of its agent is over: the person has the mouse and the keyboard back.
pub fn rest(app: &App, thread: ThreadId) {
    if let Some(session) = app.desktops.computer.acting.lock().get(&thread) {
        let _ = session.orders.send(Order::Rest);
    }
}

/// Ends what acts for a conversation. Whether anything did.
fn end(app: &App, thread: ThreadId) -> bool {
    let session = app.desktops.computer.acting.lock().remove(&thread);
    session.is_some_and(|session| session.orders.send(Order::End).is_ok())
}

/// The same, and waits until it is gone.
pub async fn stop(app: &'static App, thread: ThreadId) -> bool {
    let was_there = end(app, thread);
    if was_there {
        let _ = timeout(GOODBYE, app.desktops.computer.alone.lock(thread)).await;
    }
    was_there
}

/// The same for a conversation that is put away, with every picture that was made for it.
pub fn forget(app: &'static App, thread: ThreadId) {
    end(app, thread);
    let folder = pictures(app, thread);
    if !folder.exists() {
        return;
    }
    host::task::spawn(async move {
        let _alone = app.desktops.computer.alone.lock(thread).await;
        if let Err(error) = in_background(move || Ok(fs::remove_dir_all(folder)?)).await {
            log!("the pictures of {thread} stay: {error:?}");
        }
    });
}

/// Nobody wants it here any more, or may.
pub fn end_all(app: &App) {
    let sessions: Vec<_> = app.desktops.computer.acting.lock().drain().collect();
    sessions.into_iter().for_each(|(_, session)| drop(session.orders.send(Order::End)));
}

/// The core ends, and leaves nothing that acts.
pub async fn close(app: &'static App) {
    let threads: Vec<_> = app.desktops.computer.acting.lock().keys().copied().collect();
    end_all(app);
    let gone = async {
        for thread in threads {
            drop(app.desktops.computer.alone.lock(thread).await);
        }
    };
    let _ = timeout(GOODBYE, gone).await;
}

/// The pictures that were made for a conversation.
fn pictures(app: &App, thread: ThreadId) -> PathBuf {
    app.dir.join("computer-use").join(thread.to_string())
}
