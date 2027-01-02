//! Conversations that work for somebody who is not at this machine.
//!
//! Such a conversation is [bound](Bound): its agent has [nothing of its own left](agents::protected), and whatever it
//! runs goes through [one door](door) into a [closed room](room) around a copy of the project. The room is opened
//! before the agent is told anything, and there is no work without it: where this machine cannot close one, the turn
//! ends with the reason.

mod commit;
mod copy;
mod door;
mod publish;
mod room;
mod secret;

pub use commit::no_filters;
pub use copy::plain;
pub use door::{answer, is_here};

use crate::{
    App, accounts, contacts, desktop,
    error::{Error, Result, refuse},
    store::{Db, Document, Tx},
    turns,
};
use agents::{Protected, Protocol, Server, protected::SERVER};
use api::{ThreadId, Time, accounts::Account, shared::Secret, threads::Thread};
use parking_lot::Mutex;
use room::Room;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{OwnedMutexGuard, watch},
    time::sleep,
};

/// A file that looks like a secret, and that somebody may read all the same for some time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Read {
    pub path: String,
    /// The very file that was meant: another in its place is not lent.
    pub identity: String,
    pub until: Time,
}

/// What a conversation is held to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bound {
    pub checkout: PathBuf,
    /// The branch its work is committed on, for one that has a branch of its own.
    pub branch: Option<String>,
    /// What is lent to it at this moment.
    #[serde(default)]
    pub reads: Vec<Read>,
}

impl Document for Option<Bound> {
    const NAME: &'static str = "bound";
    type Id = ThreadId;
}

impl Bound {
    /// What a conversation is held to at this moment, if it is.
    pub fn of(db: &Db, thread: ThreadId) -> Result<Option<Self>> {
        contacts::bound(db, thread, <Option<Self>>::of(db, thread)?)
    }

    /// Another word for each thing it can be held to.
    fn edition(&self) -> Result<String> {
        let digest = Sha256::digest(serde_json::to_vec(self)?);
        Ok(digest.iter().take(12).map(|byte| format!("{byte:02x}")).collect())
    }
}

pub fn is_bound(db: &Db, thread: ThreadId) -> Result<bool> {
    Ok(Bound::of(db, thread)?.is_some())
}

/// What kind of secret words look like, if they do.
pub fn secret_in(text: &[u8]) -> Option<Secret> {
    secret::text(text)
}

/// The same of the name of a file.
pub fn secret_named(path: &str) -> Option<Secret> {
    secret::path(path)
}

/// What tells a file in a project from any other, if there is one right there and no link leads to it.
pub fn identity(root: &Path, path: &str) -> Option<String> {
    let is_plain = Path::new(path).components().all(|part| matches!(part, Component::Normal(_)));
    let real = root.join(path);
    let is_it = is_plain && !path.contains('\\') && plain(&real).is_some_and(|found| found == real);
    let look = is_it.then(|| host::look(&real).ok()).flatten().filter(|look| look.is_file())?;
    Some(copy::identity(&real, &look))
}

/// The rooms of the conversations whose agent runs.
#[derive(Default)]
pub struct Rooms(Mutex<HashMap<ThreadId, Arc<Seat>>>);

/// The place of a conversation among them. One command at a time has the room.
#[derive(Default)]
struct Seat {
    room: Arc<tokio::sync::Mutex<Option<Room>>>,
    /// What was lent to it.
    reads: Mutex<Vec<Read>>,
    /// Said once nothing more may run in it.
    over: watch::Sender<bool>,
}

impl Rooms {
    fn seat(&self, thread: ThreadId) -> Arc<Seat> {
        self.0.lock().entry(thread).or_default().clone()
    }

    /// Closes the room of a conversation, and ends what runs in it.
    pub fn close(&self, thread: ThreadId) {
        if let Some(seat) = self.0.lock().remove(&thread) {
            seat.over.send_replace(true);
        }
    }
}

/// The owner lends more, or less: a room with a file in it that is no longer lent is closed, whatever it does.
pub fn check_lent(tx: &mut Tx) {
    tx.then(|app| {
        let seats: Vec<_> = app.protected.0.lock().iter().map(|(id, seat)| (*id, seat.clone())).collect();
        for (thread, seat) in seats {
            let had = seat.reads.lock().clone();
            let now = app.read(|view| Ok(Bound::of(view, thread)?.map(|bound| bound.reads).unwrap_or_default()));
            let now = now.unwrap_or_default();
            if had.iter().any(|read| !now.contains(read)) {
                app.protected.close(thread);
            }
        }
    });
}

/// The folder the rooms are made in. No room outlives its core.
fn folder(app: &App) -> PathBuf {
    app.dir.join("protected")
}

pub fn start(app: &'static App) {
    let left = folder(app);
    host::task::spawn_blocking(move || copy::wipe(&left));
}

/// Has the room of a conversation ready before its agent is told anything. There is none for one that is free.
pub async fn ready(app: &'static App, thread: ThreadId) -> Result<()> {
    let bound = app.write(|tx| {
        let bound = Bound::of(tx, thread)?;
        if bound.is_some() {
            // What was opened before would go on outside of the room.
            desktop::close_all(tx, thread)?;
        }
        Ok(bound)
    })?;
    match bound {
        Some(bound) if !is_echo(app, thread)? => enter(app, thread, &bound).await.map(drop),
        _ => Ok(()),
    }
}

/// Whether the agent of a conversation only repeats what it is told, and runs nothing.
fn is_echo(app: &'static App, thread: ThreadId) -> Result<bool> {
    let provider = app.read(|view| Ok(view.get::<Thread>(thread)?.provider_id.clone()))?;
    Ok(app.providers.get(&provider)?.protocol == Some(Protocol::Echo))
}

/// A room that somebody is in.
struct Taken {
    seat: Arc<Seat>,
    room: OwnedMutexGuard<Option<Room>>,
}

/// Takes the room of a conversation, once it is free. One that was made for something else is closed first.
async fn enter(app: &'static App, thread: ThreadId, bound: &Bound) -> Result<Taken> {
    let (seat, edition) = (app.protected.seat(thread), bound.edition()?);
    let mut room = seat.room.clone().lock_owned().await;
    if room.as_ref().is_none_or(|room| room.edition != edition) {
        *room = None;
        let secrets = app.read(|view| secrets(app, view, thread, bound))?;
        let place = host::place(&folder(app))?;
        *room = Some(Room::open(bound, edition.clone(), secrets, &place).await?);
        seat.reads.lock().clone_from(&bound.reads);
        if let Some(until) = bound.reads.iter().map(|read| read.until).min() {
            // What was lent does not stay in a room that nobody uses.
            host::task::spawn(async move {
                sleep(until - Time::now()).await;
                let seat = app.protected.seat(thread);
                let mut room = seat.room.lock().await;
                if room.as_ref().is_some_and(|room| room.edition == edition) {
                    *room = None;
                }
            });
        }
    }
    Ok(Taken { seat, room })
}

/// Where the logins of this machine are, and what else is nobody's business.
fn secrets(app: &App, db: &Db, thread: ThreadId, bound: &Bound) -> Result<Vec<PathBuf>> {
    let thread = db.get::<Thread>(thread)?;
    let account = db.get::<Account>(thread.account_id)?;
    let provider = app.providers.get(&thread.provider_id)?;
    let data = plain(&app.dir).unwrap_or_else(|| app.dir.clone());
    // A project in the folder of the core has a room of its own there. The rest of that folder stays out all the same.
    let own = match bound.checkout.starts_with(&data) && bound.checkout != data {
        true => ["boite.db", "core.json", "keys.json", "machines", "unreadable"].map(|name| data.join(name)).to_vec(),
        false => vec![data],
    };
    let home = env::home_dir().unwrap_or_default();
    let usual = [".claude", ".codex", ".ssh", ".aws", ".config"].map(|name| home.join(name));
    let mut set = variables();
    set.extend(provider.env(account.isolation_dir.as_deref()).into_iter().filter_map(|(name, to)| Some((name, to?))));
    let named = set.iter().filter(|(name, to)| names_secret(name) && Path::new(to).is_absolute());
    let named = named.map(|(_, to)| PathBuf::from(to)).collect::<Vec<_>>();
    let logins = accounts::share::logins(&provider).folders;
    let all = [own, usual.to_vec(), named, logins, account.isolation_dir.map(PathBuf::from).into_iter().collect()];
    // Pi may keep its own in the folder it works in.
    let all = all.concat().into_iter().map(|path| bound.checkout.join(path));
    Ok(all.map(|path| plain(&path).unwrap_or(path)).collect())
}

/// All that is set for this core, as far as it is text.
fn variables() -> HashMap<String, String> {
    env::vars_os().filter_map(|(name, to)| Some((name.into_string().ok()?, to.into_string().ok()?))).collect()
}

/// Whether a variable says by its name that it leads to a login.
fn names_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let known =
        ["codex_home", "claude_config_dir", "aws_config_file", "dsh_home", "opencode_config", "opencode_config_dir"];
    let after = |word: &str| name.find(word).is_some_and(|at| name[at + word.len()..].contains("file"));
    known.contains(&&*name)
        || name.contains("credential")
        || ["auth", "token", "secret", "apikey", "api_key"].iter().any(|word| after(word))
}

/// Whether the agent of a conversation could work in a closed room, here and with what it is let do.
pub fn can_hold(app: &App, thread: &Thread) -> Result<bool> {
    let Some(protocol) = app.providers.get(&thread.provider_id)?.protocol else { return Ok(false) };
    let has_walls = host::sandbox::Sandbox::is_there();
    Ok(agents::protected::refusal(protocol, &thread.provider_id, has_walls).is_none()
        && agents::protected::keeps(protocol, &thread.provider_id, thread.permission_mode))
}

/// What the agent of a bound conversation is [started with](agents::Session::protected). An agent that nothing holds is
/// refused.
pub fn hold(app: &App, db: &Db, session: &mut agents::Session, protocol: Protocol, thread: &Thread) -> Result<()> {
    let Some(bound) = Bound::of(db, thread.id)? else { return Ok(()) };
    let (provider, mode) = (&*thread.provider_id, session.permission_mode);
    if let Some(why) = agents::protected::refusal(protocol, provider, host::sandbox::Sandbox::is_there()) {
        refuse!("execution.provider: {why}");
    }
    if !agents::protected::keeps(protocol, provider, mode) {
        let mode = api::to_value(&mode)?;
        refuse!("execution.permissionMode: {provider} cannot enforce {}", mode.as_str().unwrap_or_default());
    }
    if protocol == Protocol::Echo {
        return Ok(());
    }
    let edition = bound.edition()?;
    let folder = home(app, thread.id).join(&edition);
    let url = format!("{}/mcp/{SERVER}", app.url);
    session.servers = vec![Server { name: SERVER.into(), url, edition: 0 }];
    let (folder, tools) = (folder.to_string_lossy().into_owned(), may_use_tools(thread));
    session.protected = Some(Protected { edition, folder, tools });
    agents::protected::settle(protocol, session);
    Ok(())
}

fn may_use_tools(thread: &Thread) -> bool {
    thread.context_mode.as_ref().is_none_or(|context| context.tools.is_none())
}

/// What the agent of a conversation has instead of the folder of the person: its settings, and what it remembers.
fn home(app: &App, thread: ThreadId) -> PathBuf {
    app.dir.join("held").join(thread.to_string())
}

/// Nothing is left of a conversation that is deleted.
pub fn erase(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        app.protected.close(thread);
        let home = home(app, thread);
        host::task::spawn_blocking(move || copy::wipe(&home));
    });
}

/// Puts what an agent reads into its own folder, and changes what it is started with. `env` is what its account asks
/// for. An agent that is free keeps everything.
pub fn dress(session: &agents::Session, protocol: Protocol, launch: &mut agents::Launch, token: &str) -> Result<()> {
    let Some(held) = &session.protected else { return Ok(()) };
    let folder = PathBuf::from(&held.folder);
    host::private_folder(&folder.join("workspace"))?;
    let machine = agents::Machine {
        home: &env::home_dir().unwrap_or_default(),
        token,
        read: &|path| std::fs::read_to_string(path).ok(),
        vars: &variables(),
    };
    let wardrobe = agents::protected::dress(protocol, session, launch, &machine).map_err(Error::Refused)?;
    for (path, text) in wardrobe.files {
        let file = folder.join(path);
        host::private_folder(file.parent().unwrap_or(&folder))?;
        std::fs::write(&file, "")?;
        host::private_file(&file)?;
        std::fs::write(&file, text)?;
    }
    for (from, path) in wardrobe.links {
        let link = folder.join(path);
        host::private_folder(link.parent().unwrap_or(&folder))?;
        if from.exists() && !link.exists() {
            host::link_file(&from, &link)?;
        }
    }
    Ok(())
}

/// What an error of the machine says to whoever asked for the work: only [`Error::Refused`] is told as it is.
fn said(error: anyhow::Error) -> Error {
    Error::Refused(format!("{error:#}"))
}

/// The turn whose agent may use the tools, and what it is held to.
fn at_work(db: &Db, thread: ThreadId) -> Result<(Bound, api::TurnId)> {
    let Some(bound) = Bound::of(db, thread)? else { refuse!("execution.tool: no captured protected turn") };
    let Some(turn) = turns::running(db, thread)? else {
        refuse!("execution.bridge: no matching active protected turn")
    };
    Ok((bound, turn.id))
}

const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);
