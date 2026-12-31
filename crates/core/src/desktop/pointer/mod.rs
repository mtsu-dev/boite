//! The mouse of a private Linux desktop, which a Dexter server that the owner runs moves for one plain instruction:
//! for what an agent sees but cannot name to `agent-desktop`. Its experiment is in Dev builds only.
//!
//! The core holds the key of the server and the way to it. The key is in a file of its own, outside of the settings and
//! the journal: nothing answers it, logs it or says it in an error.

mod link;
mod play;
mod player;
mod wire;

use super::{Desktop, active, computer, known, support};
use crate::{
    App, disk,
    error::{Error, Result, refuse},
    router::Ctx,
    secrets::check_link,
    settings::{experiments, settings},
    store::Db,
    token,
};
use api::{
    ThreadId,
    desktop::{INSTRUCTION, Kind, POINTING, PointParams, Pointed, PointerKeyAnswer, PointerKeyParams, PointerStatus},
};
use host::desktop::{Mouse, Way};
use parking_lot::Mutex;
use play::Order;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    fmt::{self, Display, Formatter},
    fs, io,
    path::PathBuf,
    time::Duration,
};
use tokio::{sync::watch, time::timeout};

/// How long an instruction has when nobody says.
const USUAL: f64 = 30.0;
/// How long the core waits for the buttons to go up before it ends itself.
const GOODBYE: Duration = Duration::from_secs(5);
/// How long a key is in the file of the display.
const COOKIE: usize = 16;

const FILE: &str = "dexter-pointer-key.json";
const SETTINGS: &str = "Settings > Experiments > Dexter pointer";
const OFF: &str = "the Dexter pointer is off: the owner turns it on in Settings > Experiments (Dev builds), or an agent \
                   asks with `boite settings request dexterPointer true --why \"...\"`";
const LINUX_ONLY: &str = "boite desktop point runs on the private Linux desktop only for now; on Windows and macOS use \
                          agent-desktop's @ref actions";
const NO_ADDRESS: &str = "no Dexter server address: the owner sets it in Settings > Experiments > Dexter pointer \
                          (setting dexterPointerUrl)";

/// What to tell each conversation whose mouse moves when it is to stop.
#[derive(Default)]
pub struct Pointer(Mutex<HashMap<ThreadId, watch::Sender<bool>>>);

/// A failure that a field of the settings can mend.
#[derive(Debug)]
struct Named(&'static str, String);

impl Display for Named {
    fn fmt(&self, to: &mut Formatter) -> fmt::Result {
        to.write_str(&self.1)
    }
}

impl std::error::Error for Named {}

/// Whether the owner wants it, and the address of the server.
fn asked_for(db: &Db) -> Result<(bool, Option<String>)> {
    let settings = settings(db)?;
    Ok((settings.dexter_pointer, settings.dexter_pointer_url.map(|url| url.0)))
}

/// Why no mouse moves here, before anybody looks at the desktop itself.
fn problem(is_on: bool, url: Option<&str>, kind: Option<Kind>, lacks: Option<&str>) -> Option<String> {
    let is_linux = host::desktop::way() == Ok(Way::Display) && kind.is_none_or(|kind| kind == Kind::X11);
    match () {
        () if !is_on => Some(OFF.into()),
        () if !is_linux => Some(LINUX_ONLY.into()),
        () => match lacks {
            Some(why) => Some(format!("no virtual desktop on this machine: {why}")),
            None => url.is_none().then(|| NO_ADDRESS.into()),
        },
    }
}

/// What a conversation is told of it, while its setting is on.
pub fn status(
    app: &'static App,
    is_owner: bool,
    kind: Option<Kind>,
    lacks: Option<&str>,
) -> Result<Option<PointerStatus>> {
    let (is_on, url) = app.read(|view| asked_for(view))?;
    if !is_on {
        return Ok(None);
    }
    let support = problem(is_on, url.as_deref(), kind, lacks).into();
    let key_saved = saved(app).is_ok_and(|key| key.is_some());
    Ok(Some(PointerStatus { support, url: url.filter(|_| is_owner), key_saved }))
}

/// The key in the file, and why it cannot be used if so.
#[derive(Serialize, Deserialize)]
struct Kept {
    key: String,
}

fn file(app: &App) -> PathBuf {
    app.dir.join(FILE)
}

/// The key, unless there is none. One that another account of this machine can read is not used.
fn saved(app: &App) -> Result<Option<String>> {
    let path = file(app);
    let read = || -> io::Result<String> {
        if !host::is_private_file(&path)? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let kept: Kept = serde_json::from_slice(&fs::read(&path)?)?;
        if is_key(&kept.key) { Ok(kept.key) } else { Err(io::ErrorKind::InvalidData.into()) }
    };
    match read() {
        Ok(key) => Ok(Some(key)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        // What is wrong with it could say a part of it.
        Err(_) => refuse!(
            { "field": "key" },
            "{FILE} in the data folder is not an owner-only file holding {{\"key\": \"<text>\"}}: save the key again in \
             {SETTINGS}"
        ),
    }
}

fn is_key(key: &str) -> bool {
    (1..=4096).contains(&key.len()) && key.bytes().all(|letter| letter.is_ascii_graphic())
}

pub async fn keep_key(
    Ctx { app, client, .. }: Ctx,
    PointerKeyParams { key }: PointerKeyParams,
) -> Result<PointerKeyAnswer> {
    let key_saved = match key {
        None => saved(app).is_ok_and(|key| key.is_some()),
        Some(None) => match fs::remove_file(file(app)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => false,
        },
        Some(Some(key)) => {
            if let Some(why) = experiments::lacks("dexterPointer") {
                refuse!({ "field": "key" }, "{why}");
            }
            if !is_key(&key) {
                let why = "key: expected the server key, 1 to 4096 printable characters without spaces";
                return Err(Error::Wrong(why.into(), json!({ "field": "key" })));
            }
            check_link(
                app,
                Some(client),
                "desktop.pointerKey: a key does not travel in plain outside a private network",
            )?;
            disk::write_private(&file(app), &serde_json::to_vec(&Kept { key })?)?;
            true
        }
    };
    Ok(PointerKeyAnswer { key_saved })
}

/// What was asked for, in the shape it can be said to a server.
fn checked(asked: &PointParams) -> Result<(String, Duration)> {
    let wrong = |field: &str, why: String| Error::Wrong(format!("{field}: {why}"), json!({ "field": field }));
    let instruction = asked.instruction.trim();
    let is_line = !instruction.is_empty() && !instruction.contains(char::is_control);
    if !is_line || instruction.encode_utf16().count() > INSTRUCTION {
        let such = "such as \"Click the Save button\"";
        return Err(wrong("instruction", format!("expected one line of 1 to {INSTRUCTION} characters, {such}")));
    }
    let seconds = asked.timeout_seconds.unwrap_or(USUAL);
    if !POINTING.contains(&seconds) {
        return Err(wrong("timeoutSeconds", format!("expected 1 to {} seconds", POINTING.end())));
    }
    Ok((instruction.into(), Duration::from_secs_f64(seconds)))
}

/// Has the server carry out one instruction on the desktop there is.
pub async fn point(Ctx { app, .. }: Ctx, asked: PointParams) -> Result<Pointed> {
    let (instruction, limit) = checked(&asked)?;
    let thread = asked.thread_id;
    let refused = |why: String| Error::Because(why, json!({ "threadId": thread }));
    let (is_on, url) = app.read(|view| {
        active(view, thread)?;
        asked_for(view)
    })?;
    let system = computer::acts_here(app).await?;
    let here = support(system).0;
    let desktop = known(app, thread, system)?;
    let kind = desktop.as_ref().map(|desktop| desktop.kind);
    if let Some(why) = problem(is_on, url.as_deref(), kind, here.support.reason.as_deref()) {
        return Err(refused(why));
    }
    let Some(desktop) = desktop else {
        return Err(refused("no desktop yet: boite desktop run <app> starts one with the app".into()));
    };
    let key = saved(app)?;
    let (playing, mut stop) = Playing::begin(app, thread)?;
    let mouse = take(app, &desktop)
        .await
        .map_err(|error| refused(format!("could not reach the desktop's display {}: {error:#}", desktop.display)))?;
    let (url, until) = (url.unwrap_or_default(), asked.until.unwrap_or_default());
    let order = Order { url, key, session: token::id::<32>(""), instruction, limit, until };
    let stopped = async { _ = stop.wait_for(|is_over| *is_over).await };
    let done = play::play(&order, mouse, stopped).await;
    drop((stop, playing));
    done.map_err(|error| {
        let field = error.downcast_ref::<Named>().map(|named| named.0);
        let why = format!("boite desktop point failed: {}", hidden(&format!("{error:#}"), order.key.as_deref()));
        match field {
            Some(field) => Error::Because(why, json!({ "threadId": thread, "field": field })),
            None => refused(why),
        }
    })
}

/// A server can say its own request back.
fn hidden(text: &str, key: Option<&str>) -> String {
    key.filter(|key| key.len() >= 4).map_or(text.into(), |key| text.replace(key, "[key]"))
}

async fn take(app: &'static App, desktop: &Desktop) -> anyhow::Result<Mouse> {
    let (display, cookie) = (desktop.display.clone(), fs::read(desktop.folder(app).join("Xauthority"))?);
    let cookie = cookie[cookie.len().saturating_sub(COOKIE)..].to_vec();
    host::task::spawn_blocking(move || Mouse::take(&display, cookie)).await?
}

/// A conversation whose mouse moves. It is none any more once this is dropped.
struct Playing {
    app: &'static App,
    thread: ThreadId,
}

impl Playing {
    fn begin(app: &'static App, thread: ThreadId) -> Result<(Self, watch::Receiver<bool>)> {
        let mut playing = app.desktops.pointer.0.lock();
        if app.ending.borrow().is_some() {
            refuse!({ "threadId": thread }, "Boite is stopping");
        }
        if playing.contains_key(&thread) {
            refuse!({ "threadId": thread }, "another point plays on this desktop; wait for it to end");
        }
        let (stop, stopped) = watch::channel(false);
        playing.insert(thread, stop);
        Ok((Self { app, thread }, stopped))
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.app.desktops.pointer.0.lock().remove(&self.thread);
    }
}

/// Nothing moves the mouse of a conversation from here on.
pub fn stop(app: &App, thread: ThreadId) {
    if let Some(stop) = app.desktops.pointer.0.lock().get(&thread) {
        stop.send_replace(true);
    }
}

pub fn stop_all(app: &'static App) {
    app.desktops.pointer.0.lock().values().for_each(|stop| _ = stop.send_replace(true));
}

/// Stops all of it, and waits until every button is up.
pub async fn close(app: &'static App) {
    stop_all(app);
    let all: Vec<_> = app.desktops.pointer.0.lock().values().cloned().collect();
    for one in all {
        let _ = timeout(GOODBYE, one.closed()).await;
    }
}
