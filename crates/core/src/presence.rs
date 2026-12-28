//! What the chat apps of this machine show of its work: "Playing Boite" in Discord, and in all that speak like it.
//!
//! Each listens at a place of its own, and several are told at once. They are looked for only while there is something
//! to show, and that ends with the desktop app that said it.

use crate::{
    App,
    error::{Error, Result, log, refuse},
    hub::ClientId,
    router::{Ctx, Routes, in_turn},
    settings::experiments::{Build, build},
    token,
    update::VERSION,
};
use api::presence::{Activity, Set, SetParams, Status, Target};
use futures_util::{Stream, StreamExt, stream::unfold};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    pin::pin,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::watch,
    time::{Instant, sleep_until, timeout},
};

/// What Boite is called there.
const APPLICATION: &str = "1575628367301058630";
const PAGE: &str = "https://mtsu.dev/projects/boite";
const ICONS: &str =
    "https://raw.githubusercontent.com/mtsu-dev/boite/69fb07667f0721fb780b5a848d154f01e9bae537/apps/shell/src-tauri";
/// They take five changes in twenty seconds.
const PACE: Duration = Duration::from_secs(4);
/// How soon one that starts later is found.
const AGAIN: Duration = Duration::from_secs(15);
const PATIENCE: Duration = Duration::from_secs(5);
const LARGEST: u32 = 64 << 10;

/// What a message between the two is.
const HELLO: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

#[derive(Default)]
pub struct Presence {
    /// What is shown, as they are told it, and the client that said so.
    wanted: watch::Sender<Option<(ClientId, Value)>>,
    /// Those that were found, with what the person sees of each that shows it.
    found: Mutex<BTreeMap<PathBuf, Option<Target>>>,
    /// Only one looks for them: what is shown can go and come back before the last look saw that it went.
    looks: tokio::sync::Mutex<()>,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Set, _>(|ctx, asked| in_turn(set(ctx, asked)));
}

async fn set(Ctx { app, client, .. }: Ctx, SetParams { activity }: SetParams) -> Result<Status> {
    let wanted = &app.presence.wanted;
    let Some(activity) = activity else {
        // Another window leaves what the desktop app shows alone.
        wanted.send_if_modified(|now| now.take_if(|(owner, _)| *owner == client).is_some());
        return Ok(app.presence.status());
    };
    let activity = check(activity)?;
    if app.hub.lock().desktop(client) != Some(true) {
        refuse!({ "field": "connection" }, "presence.set takes an activity from the desktop app of this machine only");
    }
    let before = wanted.send_replace(Some((client, shown(&activity))));
    if before.is_none() {
        host::task::spawn(look(app));
    }
    if before.is_none_or(|(owner, _)| owner != client) {
        let left = app.hub.lock().departure(client);
        host::task::spawn(async move {
            left.await;
            app.presence.wanted.send_if_modified(|now| now.take_if(|(owner, _)| *owner == client).is_some());
        });
    }
    Ok(app.presence.status())
}

/// They refuse a line that is shorter or longer.
fn check(activity: Activity) -> Result<Activity> {
    let is_line = |line: &str| line.trim().chars().count() >= 2 && line.chars().count() <= 128;
    let wrong = |what: &str| Err(Error::Invalid(format!("activity.{what}")));
    match &activity {
        Activity { details, .. } if !is_line(details) => wrong("details must be text of 2 to 128 characters"),
        Activity { state: Some(state), .. } if !is_line(state) => wrong("state must be text of 2 to 128 characters"),
        Activity { button: Some(button), .. } if button.trim().is_empty() || button.chars().count() > 32 => {
            wrong("button must be text of 1 to 32 characters")
        }
        _ => Ok(activity),
    }
}

/// An activity as they take it, under the name and the icon of this build.
fn shown(activity: &Activity) -> Value {
    let (name, image) = match build(&VERSION) {
        Build::Release => ("Boite", "boite".into()),
        Build::Nightly => ("boite (de nuit)", format!("{ICONS}/icons-nightly/128x128@2x.png")),
        Build::Dev => ("Boite Dev", format!("{ICONS}/icons-dev/128x128@2x.png")),
    };
    let mut shown = json!({
        "type": 0, "name": name, "details": activity.details,
        "assets": { "large_image": image, "large_text": name },
    });
    if let Some(state) = &activity.state {
        shown["state"] = json!(state);
    }
    if let Some(since) = activity.started_at {
        shown["timestamps"] = json!({ "start": since });
    }
    if let Some(button) = &activity.button {
        shown["buttons"] = json!([{ "label": button, "url": PAGE }]);
    }
    shown
}

impl Presence {
    fn status(&self) -> Status {
        let targets = self.found.lock().values().flatten().cloned().collect();
        Status { active: self.wanted.borrow().is_some(), targets }
    }
}

/// Finds those that listen, for as long as there is something to show.
async fn look(app: &'static App) {
    let _alone = app.presence.looks.lock().await;
    let mut wanted = app.presence.wanted.subscribe();
    while wanted.borrow_and_update().is_some() {
        for path in host::chat_apps() {
            if !app.presence.found.lock().contains_key(&path) {
                app.presence.found.lock().insert(path.clone(), None);
                host::task::spawn(async move {
                    match tell(app, &path).await {
                        // It stays among those found, or it would be tried and said again and again.
                        Err(error) if error.kind() == io::ErrorKind::InvalidInput => return log!("{error}"),
                        // Nobody listens there any more, or it is something else that does.
                        _ => {}
                    }
                    if app.presence.found.lock().remove(&path).flatten().is_some() {
                        changed(app);
                    }
                });
            }
        }
        let over = wanted.wait_for(Option::is_none);
        if timeout(AGAIN, over).await.is_ok() {
            return;
        }
    }
}

fn changed(app: &'static App) {
    let status = app.presence.status();
    app.hub.lock().emit(&status);
}

/// Has one show what there is to show, until there is nothing more or it leaves.
async fn tell(app: &'static App, path: &Path) -> io::Result<()> {
    let mut wanted = app.presence.wanted.subscribe();
    let (from, mut to) = tokio::io::split(host::dial(path).await?);
    let mut told = pin!(messages(from));
    write(&mut to, HELLO, &json!({ "v": 1, "client_id": APPLICATION })).await?;
    let Some((FRAME, ready)) = timeout(PATIENCE, told.next()).await? else { return Ok(()) };
    let user = ["global_name", "username"].into_iter().find_map(|name| ready["data"]["user"][name].as_str());
    let target = Target { socket: label(path), user: user.filter(|user| !user.is_empty()).map(Into::into) };
    let (mut last, mut free) = (None, Instant::now());
    loop {
        let Some((_, now)) = wanted.borrow_and_update().clone() else {
            return write(&mut to, FRAME, &order(None)).await;
        };
        tokio::select! {
            () = sleep_until(free), if last.as_ref() != Some(&now) => {
                write(&mut to, FRAME, &order(Some(&now))).await?;
                (last, free) = (Some(now), Instant::now() + PACE);
            }
            Ok(()) = wanted.changed() => {}
            heard = told.next() => match heard {
                None | Some((CLOSE, _)) => return Ok(()),
                Some((PING, body)) => write(&mut to, PONG, &body).await?,
                Some((FRAME, answer)) if answer["cmd"] == "SET_ACTIVITY" => {
                    let shows = (answer["evt"] != "ERROR").then(|| target.clone());
                    let before = app.presence.found.lock().insert(path.into(), shows.clone()).flatten();
                    if before != shows {
                        changed(app);
                    }
                }
                Some(_) => {}
            },
        }
    }
}

fn order(activity: Option<&Value>) -> Value {
    let mut arguments = json!({ "pid": std::process::id() });
    if let Some(activity) = activity {
        arguments["activity"] = activity.clone();
    }
    json!({ "cmd": "SET_ACTIVITY", "args": arguments, "nonce": token::id::<8>("") })
}

/// `discord-ipc-0`, after the folder of an app that comes in a sandbox: `app/com.discordapp.Discord/discord-ipc-0`.
fn label(path: &Path) -> String {
    let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
    let sandbox = parts.iter().position(|part| *part == "app" || *part == ".flatpak" || part.starts_with("snap."));
    parts[sandbox.unwrap_or(parts.len().saturating_sub(1))..].join("/")
}

/// A message is what it is, its length, and that much JSON.
async fn write(to: &mut (impl AsyncWrite + Unpin), what: u32, body: &Value) -> io::Result<()> {
    let body = body.to_string();
    let mut message = [what.to_le_bytes(), (body.len() as u32).to_le_bytes()].concat();
    message.extend(body.as_bytes());
    to.write_all(&message).await?;
    to.flush().await
}

fn messages(from: impl AsyncRead + Unpin) -> impl Stream<Item = (u32, Value)> {
    unfold(from, |mut from| async move {
        let (what, length) = (from.read_u32_le().await.ok()?, from.read_u32_le().await.ok()?);
        let mut body = vec![0; length.min(LARGEST + 1) as usize];
        if length > LARGEST || from.read_exact(&mut body).await.is_err() {
            return None;
        }
        Some(((what, serde_json::from_slice(&body).unwrap_or_default()), from))
    })
}
