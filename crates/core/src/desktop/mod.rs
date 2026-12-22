//! The desktop of a conversation: a screen nobody sees, where its agent runs programs that have windows and drives
//! them. The screen, the keyboard, the sound and the session of the person are never reached.
//!
//! What makes the screen and what runs on it are children of the host, so a desktop outlives this core. It ends with its
//! conversation, or when a part of it does.

mod alone;
mod programs;
mod tool;
mod x11;

use crate::{
    App,
    error::{Error, Result, log, refuse},
    policy,
    router::{Ctx, Routes},
    shared::Turnstile,
    store::{Db, Tx},
};
use api::{
    ThreadId, Time,
    desktop::{
        Backend, DesktopSupport, Kind, LONGEST, MARK, Ran, Run, RunParams, SIDES, Session, Start, StartParams, Started,
        Status, StatusAnswer, Stop, Stopped, Tool, USUAL, WORDS,
    },
    policy::Rule,
    threads::{Thread, ThreadParams},
};
use host::{ChildId, Host, Spec, desktop::Way};
use parking_lot::Mutex;
use programs::{Program, follow, ready};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{task::JoinHandle, time::timeout};

/// How long a program has to end by itself.
const GRACE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Desktops {
    /// One start at a time for each conversation.
    starts: Turnstile,
    /// What follows each program until it ends.
    followed: Mutex<HashMap<ChildId, JoinHandle<()>>>,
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
}

impl Desktop {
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

fn key(thread: ThreadId) -> String {
    format!("desktop/{thread}")
}

fn of(db: &Db, thread: ThreadId) -> Result<Option<Desktop>> {
    db.document(&key(thread))
}

/// Changes a desktop, unless it is gone or another one by now.
fn edit(app: &'static App, thread: ThreadId, id: &str, change: impl FnOnce(&mut Desktop)) -> Result<Option<Desktop>> {
    app.write(|tx| {
        let Some(mut desktop) = of(tx, thread)?.filter(|desktop| desktop.id == id) else { return Ok(None) };
        change(&mut desktop);
        tx.put_document(&key(thread), &desktop)?;
        Ok(Some(desktop))
    })
}

pub fn routes(routes: &mut Routes) {
    routes.call::<Status, _>(status);
    routes.call::<Start, _>(start);
    routes.call::<Run, _>(run);
    routes.write::<Stop>(|tx, ThreadParams { thread_id }| {
        tx.get::<Thread>(thread_id)?;
        Ok(Stopped { stopped: close(tx, thread_id, |_| true)? })
    });
    routes.call::<Tool, _>(tool::tool);
}

/// What a desktop is made of here, or what stands in the way.
fn support() -> (DesktopSupport, Option<(Kind, Vec<PathBuf>)>) {
    let forbidden = "the policy of your organization turns it off, rule agentDesktop";
    let is_forbidden = policy::forbids(Rule::AgentDesktop);
    let way = if is_forbidden { Err(forbidden.into()) } else { host::desktop::way() };
    let (reason, missing, found) = match way {
        Ok(Way::Hidden) => (None, None, Some((Kind::Windows, vec![]))),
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
fn needed() -> Result<(Kind, Vec<PathBuf>)> {
    let (support, found) = support();
    let why = support.support.reason.unwrap_or_default();
    found.ok_or_else(|| Error::Refused(format!("There is no desktop on this machine: {why}.")))
}

async fn status(Ctx { app, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<StatusAnswer> {
    let desktop = app.read(|view| {
        view.get::<Thread>(thread_id)?;
        of(view, thread_id)
    })?;
    Ok(StatusAnswer {
        support: support().0,
        session: desktop.map(|desktop| desktop.session()),
        backend: Backend::AgentDesktop,
    })
}

async fn start(Ctx { app, .. }: Ctx, asked: StartParams) -> Result<Started> {
    let size = (asked.width.unwrap_or(USUAL.0), asked.height.unwrap_or(USUAL.1));
    if !SIDES.contains(&size.0) || !SIDES.contains(&size.1) {
        return Err(Error::Invalid(format!("a desktop is {} to {} pixels on each side", SIDES.start(), SIDES.end())));
    }
    Ok(Started { session: open(app, asked.thread_id, size).await?.session() })
}

/// The desktop of a conversation, which is made when it has none.
async fn open(app: &'static App, thread: ThreadId, size: (u32, u32)) -> Result<Desktop> {
    let _alone = app.desktops.starts.lock(app.dir.join(key(thread))).await;
    let known = app.read(|view| {
        active(view, thread)?;
        of(view, thread)
    })?;
    if let Some(desktop) = known {
        return Ok(desktop);
    }
    let (kind, tools) = needed()?;
    // Such as `k3v9q2m7x1`: it is in the name of a socket, which is short.
    let id = String::from_utf8_lossy(&api::random::<10>("")).into_owned();
    let folder = folder(app, &id);
    host::private_folder(&folder)?;
    let mut parts = vec![];
    let made = match kind {
        Kind::X11 => x11::make(app, &folder, &tools, size, &mut parts).await,
        Kind::Windows => hidden(app, &folder, &id, &mut parts).await,
    };
    let children: Vec<_> = parts.iter().map(|part| part.id).collect();
    let saved =
        made.map_err(|error| Error::Refused(format!("The desktop did not start: {error:#}."))).and_then(|made| {
            let (display, size, mut env) = made;
            env.insert(MARK.into(), id.clone());
            env.insert("AGENT_DESKTOP_HOME".into(), folder.join("agent-desktop").to_string_lossy().into_owned());
            let (started_at, parts, programs) = (Time::now(), children.clone(), vec![]);
            let desktop = Desktop { id, kind, display, size, started_at, env, parts, programs };
            app.write(|tx| {
                // It may have been put away meanwhile, and nobody would end this.
                active(tx, thread)?;
                tx.put_document(&key(thread), &desktop)
            })?;
            Ok(desktop)
        });
    match &saved {
        Ok(desktop) => parts.into_iter().for_each(|part| programs::hold(app, thread, &desktop.id, part)),
        Err(_) => {
            children.into_iter().for_each(|child| app.host.discard(child));
            drop(parts);
            fs::remove_dir_all(folder)?;
        }
    }
    saved
}

fn active(db: &Db, thread: ThreadId) -> Result<()> {
    if db.get::<Thread>(thread)?.archived {
        refuse!("This conversation is archived. Restore it to use its desktop.");
    }
    Ok(())
}

type Made = (String, (u32, u32), BTreeMap<String, String>);

/// Windows has the desktop. It is there for as long as one of its programs is, so one is.
async fn hidden(app: &'static App, folder: &Path, id: &str, parts: &mut Vec<host::Child>) -> anyhow::Result<Made> {
    let name = format!("boite-{id}");
    let args = vec!["desktop-hold".into(), name.clone()];
    let program = app.program.to_string_lossy().into_owned();
    let spec = Spec { program, args, cwd: folder.to_string_lossy().into_owned(), ..Spec::default() };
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
    let (program, followed) = programs::start(app, &desktop, command, &cwd).await?;
    let (child, ran) = (program.child, program.app.clone());
    let changed = edit(app, thread_id, &desktop.id, |desktop| desktop.add(program))?;
    let Some(desktop) = changed else {
        app.host.discard(child);
        refuse!("The desktop was stopped meanwhile.")
    };
    if let Some(followed) = followed {
        follow(app, thread_id, &desktop.id, followed);
    }
    Ok(Ran { app: ran, session: desktop.session() })
}

/// Ends the desktop of a conversation that is put away.
pub fn close_all(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    close(tx, thread, |_| true).map(drop)
}

/// Nobody finds it from here on, and its programs end. Whether there was one that `is_it`.
fn close(tx: &mut Tx, thread: ThreadId, is_it: impl FnOnce(&Desktop) -> bool) -> Result<bool> {
    let Some(desktop) = of(tx, thread)?.filter(is_it) else { return Ok(false) };
    tx.execute("DELETE FROM documents WHERE id = ?1", [key(thread)])?;
    tx.then(move |app| drop(tokio::spawn(end(app, desktop))));
    Ok(true)
}

/// What runs on the screen first, so that none of it sees the screen go.
async fn end(app: &'static App, desktop: Desktop) {
    let programs = desktop.programs.iter().map(|program| program.child).collect();
    for children in [programs, desktop.parts.clone()] {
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
    let folder = desktop.folder(app);
    if let Err(error) = fs::remove_dir_all(&folder) {
        log!("{} stays: {error}", folder.display());
    }
}

/// Takes back the desktops the last core left whole. Gives the children that belong to none, which the host ends.
pub fn recover(app: &'static App, survivors: Vec<host::Status>) -> Result<Vec<host::Status>> {
    let mut left: HashMap<_, _> = survivors.into_iter().map(|status| (status.child, status)).collect();
    let mut kept = vec![];
    app.write(|tx| {
        let threads = "SELECT substr(id, 9) FROM documents WHERE id LIKE 'desktop/%'";
        for thread in tx.all::<ThreadId>(threads, [], |row| row.get(0))? {
            let Some(desktop) = of(tx, thread)? else { continue };
            let is_whole = desktop.parts.iter().all(|part| left.get(part).is_some_and(|part| part.exit.is_none()));
            if is_whole {
                kept.push((thread, desktop))
            } else {
                tx.execute("DELETE FROM documents WHERE id = ?1", [key(thread)])?;
            }
        }
        Ok(())
    })?;
    for (thread, desktop) in &kept {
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
