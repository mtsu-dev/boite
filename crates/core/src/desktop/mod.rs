//! The desktop of a conversation: a screen nobody sees, where its agent runs programs that have windows and drives
//! them. The screen, the keyboard, the sound and the session of the person are never reached.
//!
//! What makes the screen and what runs on it are children of the host, so a desktop outlives this core. It ends with its
//! conversation, or when a part of it does.

mod alone;
pub mod computer;
pub mod pointer;
mod programs;
mod tool;
mod x11;

use crate::{
    App, asks,
    error::{Error, Result, log, refuse},
    policy, protected,
    router::{Ctx, Routes},
    shared::Turnstile,
    store::{Db, Document, Tx},
    token,
};
use api::{
    Stopped, ThreadId, Time,
    desktop::{
        Backend, ComputerUse, DesktopSupport, Kind, LONGEST, MARK, Point, PointerKey, Ran, Run, RunParams, SIDES,
        Session, Start, StartParams, Started, Status, StatusAnswer, Stop, Tool, USUAL, WORDS, computer::System,
    },
    policy::Rule,
    threads::{Thread, ThreadParams},
};
use host::{
    ChildId, Host, Spec,
    desktop::Way,
    task::{Task, spawn_blocking},
};
use parking_lot::Mutex;
use programs::{Program, follow, ready};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{sync::watch, time::timeout};

/// How long a program has to end by itself.
const GRACE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Desktops {
    /// One start at a time for each conversation.
    starts: Turnstile<ThreadId>,
    /// What follows each program until it ends.
    followed: Mutex<HashMap<ChildId, Task<()>>>,
    /// Whose desktop is ending, once for each.
    ending: watch::Sender<Vec<ThreadId>>,
    computer: computer::Computer,
    pointer: pointer::Pointer,
}

/// A desktop that runs, for the core that comes next too.
#[derive(Clone, Serialize, Deserialize)]
struct Desktop {
    /// Its name, which no other has: the one of its folder too.
    id: String,
    kind: Kind,
    display: String,
    size: (u32, u32),
    started_at: Time,
    env: BTreeMap<String, String>,
    /// What makes the screen, in the order it started. Without one of them there is none.
    parts: Vec<ChildId>,
    programs: Vec<Program>,
    /// Those that ended and are not in that list any more. What they left there ends with the desktop.
    #[serde(default)]
    older: Vec<ChildId>,
}

impl Desktop {
    /// What all that is started there has among its variables.
    fn mark(&self) -> String {
        format!("{MARK}={}", self.id)
    }

    fn session(&self) -> Session {
        Session {
            kind: self.kind,
            display: self.display.clone(),
            width: self.size.0,
            height: self.size.1,
            started_at: self.started_at,
            env: self.env.clone(),
            apps: self.programs.iter().map(|program| program.app.clone()).collect(),
        }
    }

    fn folder(&self, app: &App) -> PathBuf {
        folder(app, &self.id)
    }
}

/// Everything a desktop writes. No path in it may be longer than the name of a socket can be.
fn folder(app: &App, id: &str) -> PathBuf {
    app.dir.join("desktops").join(id)
}

/// That of a conversation, if it has one.
type Its = Option<Desktop>;

impl Document for Its {
    const NAME: &'static str = "desktop";
    type Id = ThreadId;
}

/// Changes a desktop, unless it is gone or another one by now.
fn edit(app: &'static App, thread: ThreadId, id: &str, change: impl FnOnce(&mut Desktop)) -> Result<Option<Desktop>> {
    app.write(|tx| {
        let Some(mut desktop) = Its::of(tx, thread)?.filter(|desktop| desktop.id == id) else { return Ok(None) };
        change(&mut desktop);
        let its = Some(desktop);
        its.put(tx, thread)?;
        Ok(its)
    })
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Status, _>(status);
    routes.call::<Start, _>(start);
    routes.call::<Run, _>(run);
    routes.call::<Stop, _>(stop);
    routes.call::<Tool, _>(tool::tool);
    routes.call::<ComputerUse, _>(computer::call);
    routes.call::<Point, _>(pointer::point);
    routes.call::<PointerKey, _>(pointer::keep_key);
}

/// What a desktop is made of here, or what stands in the way. `system` is that of the [Codex Computer Use](computer)
/// that acts here: on Windows it uses the real mouse, so its programs are on the desktop of the person.
fn support(system: Option<System>) -> (DesktopSupport, Option<(Kind, Vec<PathBuf>)>) {
    let is_forbidden = policy::forbids(Rule::AgentDesktop);
    let way = if is_forbidden { Err(computer::FORBIDDEN.into()) } else { host::desktop::way() };
    let (reason, missing, found) = match way {
        _ if !is_forbidden && system == Some(System::Windows) => (None, None, Some((Kind::Session, vec![]))),
        Ok(Way::Hidden) => (None, None, Some((Kind::Windows, vec![]))),
        Ok(Way::Behind) => (None, None, Some((Kind::Macos, vec![]))),
        Ok(Way::Display) => match x11::find() {
            Ok(tools) => (None, None, Some((Kind::X11, tools))),
            Err(missing) => {
                let names = missing.join(" ");
                let why = format!("missing {}: install them, such as with apt install {names}", missing.join(", "));
                (Some(why), Some(missing), None)
            }
        },
        Err(why) => (Some(why), None, None),
    };
    (
        DesktopSupport {
            support: reason.into(),
            missing: missing.map(|names| names.into_iter().map(Into::into).collect()),
        },
        found,
    )
}

/// How this machine makes a desktop, for whoever cannot do without.
async fn needed(app: &'static App) -> Result<(Kind, Vec<PathBuf>)> {
    let (support, found) = support(computer::acts_here(app).await?);
    let why = support.support.reason.unwrap_or_default();
    let said = json!({ "says": "desktop-none", "why": why });
    found.ok_or_else(|| Error::Because(format!("There is no desktop on this machine: {why}."), said))
}

async fn status(Ctx { app, caller, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<StatusAnswer> {
    app.read(|view| view.get::<Thread>(thread_id))?;
    let computer_use = computer::status(app, thread_id).await?;
    let system = computer_use.as_ref().and_then(|status| status.support.platform);
    let backend = if system.is_some() { Backend::CodexComputerUse } else { Backend::AgentDesktop };
    let session = known(app, thread_id, system)?.map(|desktop| desktop.session());
    let support = support(system).0;
    let kind = session.as_ref().map(|session| session.kind);
    let pointer = pointer::status(app, !caller.is_agent(), kind, support.support.reason.as_deref())?;
    Ok(StatusAnswer { support, session, backend, computer_use, pointer })
}

async fn stop(Ctx { app, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Stopped> {
    let is_desktop = {
        // One that still starts is no desktop yet, and would come up once this has answered.
        let _alone = app.desktops.starts.lock(thread_id).await;
        app.write(|tx| {
            tx.get::<Thread>(thread_id)?;
            close(tx, thread_id, |_| true)
        })?
    };
    // Nothing of it runs any more once this says so, whoever stopped it first.
    let mut ending = app.desktops.ending.subscribe();
    let is_ending = ending.borrow().contains(&thread_id);
    let _ = ending.wait_for(|ending| !ending.contains(&thread_id)).await;
    let is_acting = computer::stop(app, thread_id).await;
    Ok(Stopped { stopped: is_acting || is_desktop || is_ending, pending: None })
}

/// The desktop of a conversation. One that was made for the other way to act on it goes: `agent-desktop` must never act
/// on that of the person, and Codex Computer Use does not see a hidden one.
fn known(app: &'static App, thread: ThreadId, system: Option<System>) -> Result<Its> {
    let desktop = app.read(|view| Its::of(view, thread))?;
    let is_old = |desktop: &Desktop| match desktop.kind {
        Kind::X11 | Kind::Macos => false,
        Kind::Windows => system == Some(System::Windows),
        Kind::Session => system != Some(System::Windows),
    };
    let Some(old) = desktop.as_ref().filter(|desktop| is_old(desktop)) else { return Ok(desktop) };
    app.write(|tx| close(tx, thread, |now| now.id == old.id))?;
    Ok(None)
}

async fn start(Ctx { app, .. }: Ctx, asked: StartParams) -> Result<Started> {
    let size = (asked.width.unwrap_or(USUAL.0), asked.height.unwrap_or(USUAL.1));
    if !SIDES.contains(&size.0) || !SIDES.contains(&size.1) {
        return Err(Error::Invalid(format!("a desktop is {} to {} pixels on each side", SIDES.start(), SIDES.end())));
    }
    if (asked.width, asked.height) != (None, None) && needed(app).await?.0 != Kind::X11 {
        let why = "a size is for a Linux desktop; this one has the size of the screen";
        return Err(Error::Invalid(why.into()));
    }
    Ok(Started { session: open(app, asked.thread_id, size).await?.session() })
}

/// The desktop of a conversation, which is made when it has none.
async fn open(app: &'static App, thread: ThreadId, size: (u32, u32)) -> Result<Desktop> {
    let _alone = app.desktops.starts.lock(thread).await;
    app.read(|view| active(view, thread))?;
    if let Some(desktop) = known(app, thread, computer::acts_here(app).await?)? {
        return Ok(desktop);
    }
    let (kind, tools) = needed(app).await?;
    // Such as `k3v9q2m7x1`: it is in the name of a socket, which is short.
    let id = token::id::<10>("");
    let folder = folder(app, &id);
    host::private_folder(&folder)?;
    let mut parts = vec![];
    let made = match kind {
        Kind::X11 => x11::make(app, &folder, &tools, size, &mut parts).await,
        Kind::Windows => hidden(app, &folder, &id, &mut parts).await,
        // It is there already, and as large as the screen.
        Kind::Session => Ok(("session".into(), (0, 0), BTreeMap::new())),
        Kind::Macos => Ok(("background".into(), (0, 0), BTreeMap::new())),
    };
    let children: Vec<_> = parts.iter().map(|part| part.id).collect();
    let failed = |error| {
        let said = json!({ "says": "desktop-failed", "error": format!("{error:#}") });
        Error::Because(format!("The desktop did not start: {error:#}."), said)
    };
    let saved = made.map_err(failed).and_then(|made| {
        let (display, size, mut env) = made;
        env.insert(MARK.into(), id.clone());
        env.insert("AGENT_DESKTOP_HOME".into(), folder.join("agent-desktop").to_string_lossy().into_owned());
        let (started_at, parts, programs) = (Time::now(), children.clone(), vec![]);
        let desktop = Desktop { id, kind, display, size, started_at, env, parts, programs, older: vec![] };
        app.write(|tx| {
            // It may have been put away meanwhile, and nobody would end this.
            active(tx, thread)?;
            Some(desktop.clone()).put(tx, thread)
        })?;
        Ok(desktop)
    });
    match &saved {
        Ok(desktop) => parts.into_iter().for_each(|part| programs::hold(app, thread, &desktop.id, part)),
        Err(_) => {
            children.into_iter().for_each(|child| app.host.discard(child));
            drop(parts);
            // On Windows a part that still ends holds it. It then goes with the next start of the core.
            let _ = fs::remove_dir_all(folder);
        }
    }
    saved
}

fn active(db: &Db, thread: ThreadId) -> Result<()> {
    if db.get::<Thread>(thread)?.archived {
        refuse!(
            { "says": "archived-desktop", "field": "archived", "expected": false },
            "This conversation is archived. Restore it to use its desktop."
        );
    }
    if protected::is_bound(db, thread)? {
        refuse!(
            { "says": "desktop-protected" },
            "This conversation runs under execution protection: what its desktop starts would run outside of it."
        );
    }
    Ok(())
}

type Made = (String, (u32, u32), BTreeMap<String, String>);

/// Windows has the desktop. It is there for as long as one of its programs is, so one is.
async fn hidden(app: &'static App, folder: &Path, id: &str, parts: &mut Vec<host::Child>) -> anyhow::Result<Made> {
    let name = format!("boite-{id}");
    let args = vec!["desktop-hold".into(), name.clone()];
    let spec = Spec { args, cwd: folder.to_string_lossy().into_owned(), ..Spec::default() };
    parts.push(app.host.spawn(Host::new_child()?, spec));
    let size = ready(parts, "the hidden desktop", |line| {
        let (width, height) = line.split_once('x')?;
        Some((width.parse().ok()?, height.parse().ok()?))
    });
    Ok((name, size.await?, BTreeMap::new()))
}

async fn run(Ctx { app, .. }: Ctx, RunParams { thread_id, command, cwd }: RunParams) -> Result<Ran> {
    let fits = |word: &String| word.len() <= LONGEST && !word.contains('\0');
    if !(1..=WORDS).contains(&command.len()) || !command.iter().all(fits) || command[0].is_empty() {
        return Err(Error::Invalid(format!("command: expected a program and its arguments, {WORDS} words at most")));
    }
    if !cwd.is_absolute() || !cwd.is_dir() {
        return Err(Error::Invalid("cwd: expected the absolute path of a folder that exists".into()));
    }
    let desktop = open(app, thread_id, USUAL).await?;
    let (program, followed) = programs::start(app, thread_id, &desktop, command, &cwd).await?;
    let (child, ran) = (program.child, program.app.clone());
    let changed = edit(app, thread_id, &desktop.id, |desktop| desktop.add(program))?;
    let Some(desktop) = changed else {
        app.host.discard(child);
        refuse!({ "says": "desktop-stopped" }, "The desktop was stopped meanwhile.")
    };
    if let Some(followed) = followed {
        follow(app, thread_id, &desktop.id, followed);
    }
    Ok(Ran { app: ran, session: desktop.session() })
}

/// Ends the desktop of a conversation that is put away.
pub fn close_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.then(move |app| computer::forget(app, thread));
    close(tx, thread, |_| true).map(drop)
}

/// Nobody finds it from here on, and its programs end. Whether there was one that `is_it`.
fn close(tx: &mut Tx, thread: ThreadId, is_it: impl FnOnce(&Desktop) -> bool) -> Result<bool> {
    let Some(desktop) = Its::of(tx, thread)?.filter(is_it) else { return Ok(false) };
    Its::forget(tx, thread)?;
    tx.then(move |app| pointer::stop(app, thread));
    tx.then(move |app| {
        app.desktops.ending.send_modify(|ending| ending.push(thread));
        host::task::spawn(async move {
            end(app, desktop).await;
            app.desktops.ending.send_modify(|ending| {
                let at = ending.iter().position(|ended| *ended == thread);
                at.map(|at| ending.swap_remove(at));
            });
        });
    });
    Ok(true)
}

/// What runs on the screen first, so that none of it sees the screen go.
async fn end(app: &'static App, desktop: Desktop) {
    let programs: Vec<_> =
        desktop.programs.iter().map(|program| program.child).chain(desktop.older.iter().copied()).collect();
    for children in [programs.clone(), desktop.parts.clone()] {
        let ends: Vec<_> = {
            let mut followed = app.desktops.followed.lock();
            children.iter().filter_map(|child| followed.remove(child)).collect()
        };
        children.into_iter().for_each(|child| app.host.kill(child, GRACE));
        let all = async {
            for end in ends {
                let _ = end.await;
            }
        };
        let _ = timeout(3 * GRACE, all).await;
    }
    programs.into_iter().for_each(|child| app.host.forget(child));
    let mark = desktop.mark();
    let _ = spawn_blocking(move || host::desktop::clear(&mark)).await;
    let folder = desktop.folder(app);
    if let Err(error) = fs::remove_dir_all(&folder) {
        log!("{} stays: {error}", folder.display());
    }
}

/// By what each that is open is found in what strayed from it, for when the host is gone.
pub fn marks(app: &'static App) -> Vec<String> {
    let all = app.read(|view| {
        let each = Its::ids(view)?.into_iter().filter_map(|thread| Its::of(view, thread).transpose());
        each.map(|desktop| desktop.map(|desktop| desktop.mark())).collect()
    });
    all.unwrap_or_else(|error| {
        log!("what strayed from the desktops goes on: {error:?}");
        vec![]
    })
}

/// Takes back the desktops the last core left whole. Gives the children that belong to none, which the host ends.
pub fn recover(app: &'static App, survivors: Vec<host::Status>) -> Result<Vec<host::Status>> {
    let mut left: HashMap<_, _> = survivors.into_iter().map(|status| (status.child, status)).collect();
    let mut kept = vec![];
    app.write(|tx| {
        for thread in Its::ids(tx)? {
            let Some(desktop) = Its::of(tx, thread)? else { continue };
            let is_whole = desktop.parts.iter().all(|part| left.get(part).is_some_and(|part| part.exit.is_none()));
            if is_whole {
                kept.push((thread, desktop))
            } else {
                let mark = desktop.mark();
                tx.then(move |_| drop(spawn_blocking(move || host::desktop::clear(&mark))));
                Its::forget(tx, thread)?;
            }
        }
        asks::own::close_all(tx)
    })?;
    for (thread, desktop) in &kept {
        left.retain(|child, _| !desktop.older.contains(child));
        let mut take = |child| left.remove(&child).map(|status| app.host.adopt(child, 0, status.received));
        for part in desktop.parts.iter().filter_map(|part| take(*part)) {
            programs::hold(app, *thread, &desktop.id, part);
        }
        for program in &desktop.programs {
            if let Some(child) = take(program.child) {
                follow(app, *thread, &desktop.id, program.again(child));
            }
        }
    }
    sweep(app, &kept)?;
    Ok(left.into_values().collect())
}

/// Deletes the folders of the desktops that are gone.
fn sweep(app: &App, kept: &[(ThreadId, Desktop)]) -> Result<()> {
    let Ok(folders) = fs::read_dir(app.dir.join("desktops")) else { return Ok(()) };
    for folder in folders {
        let folder = folder?.path();
        if !kept.iter().any(|(_, desktop)| desktop.folder(app) == folder) {
            fs::remove_dir_all(folder)?;
        }
    }
    Ok(())
}
