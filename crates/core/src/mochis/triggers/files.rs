//! The files of a project that wake a mochi.
//!
//! Each trigger has a task that listens to the folders its patterns can mean, and tells what changed there once it has
//! gathered for a moment. The folder stays the one it was when somebody asked: another in its place, or a link that
//! leads elsewhere by now, tells nothing.

use super::{
    all,
    glob::Glob,
    may_wake,
    waiting::{Held, PATHS, Root, caught, note, skip},
};
use crate::{
    App,
    error::{Result, log},
    store::{Db, Document, Tx},
};
use api::{
    ProjectId, TriggerId,
    projects::Project,
    triggers::{Event, Source, Trigger, Unwatched},
    turns::{Turn, TurnStatus},
};
use host::{Tree, identity};
use parking_lot::Mutex;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    task::{AbortHandle, spawn_blocking},
    time::{Instant, sleep, timeout_at},
};

/// The folders that one trigger watches, at most.
const FOLDERS: usize = 512;
/// How long one that cannot watch leaves it. In the end, and where there are too many folders, it is as long as this.
const SOON: Duration = Duration::from_secs(2);
const LATER: Duration = Duration::from_secs(60);
const NEVER: [&str; 3] = [".git", "node_modules", ".boite"];
/// What tools write. A pattern that names one means it.
const WRITTEN: [&str; 9] = ["dist", "target", ".venv", "venv", "__pycache__", ".next", ".nuxt", "build", "coverage"];
const LONGEST_IGNORE: u64 = 64 * 1024;

pub type Watches = Mutex<HashMap<TriggerId, Watch>>;

pub struct Watch {
    what: What,
    task: AbortHandle,
}

#[derive(Clone, PartialEq)]
struct What {
    project: ProjectId,
    root: Root,
    patterns: Vec<String>,
    debounce: Duration,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Where the folder of its project really is, or would be.
pub fn root(db: &Db, trigger: &Trigger) -> Result<Option<Root>> {
    let Source::File { project_id, .. } = &trigger.own.source else { return Ok(None) };
    let Some(project) = db.find::<Project>(*project_id)? else { return Ok(None) };
    let folder = PathBuf::from(project.path);
    let there = folder.ancestors().find_map(|above| Some((above, above.canonicalize().ok()?)));
    let real = there
        .map_or_else(|| folder.clone(), |(above, real)| real.join(folder.strip_prefix(above).unwrap_or(Path::new(""))));
    Ok(Some(Root { folder, real }))
}

/// Watches what has to be, and nothing else.
pub fn follow(app: &'static App) {
    let mut watches = app.watches.lock();
    let wanted = match app.write(wanted) {
        Ok(wanted) => wanted,
        Err(error) => return log!("the files of triggers: {error:?}"),
    };
    watches.retain(|id, watch| wanted.get(id) == Some(&watch.what));
    for (id, what) in wanted {
        watches.entry(id).or_insert_with(|| {
            let task = tokio::spawn(watch(app, id, what.clone())).abort_handle();
            Watch { what, task }
        });
    }
}

fn wanted(tx: &mut Tx) -> Result<HashMap<TriggerId, What>> {
    let mut found = HashMap::new();
    for trigger in all(tx)? {
        let Source::File { project_id: project, patterns, debounce_ms } = &trigger.own.source else { continue };
        if !may_wake(tx, &trigger)? {
            if trigger.watch_unavailable {
                note(tx, trigger.id, |trigger| {
                    (trigger.watch_unavailable, trigger.watch_unavailable_reason) = (false, None)
                })?;
            }
            continue;
        }
        let mut held = Held::of(tx, trigger.id)?;
        let path = tx.get::<Project>(*project)?.path;
        // Its person moved the project: that is where it is now.
        if held.root.as_ref().is_none_or(|root| root.folder != Path::new(&path)) {
            held.root = root(tx, &trigger)?;
            held.put(tx, trigger.id)?;
        }
        let (Some(root), debounce) = (held.root, Duration::from_millis(*debounce_ms)) else { continue };
        found.insert(trigger.id, What { project: *project, root, patterns: patterns.clone(), debounce });
    }
    Ok(found)
}

async fn watch(app: &'static App, id: TriggerId, what: What) {
    let mut rest = SOON;
    loop {
        let Err(error) = listen(app, id, &what, &mut rest).await;
        let is_many = error.kind() == io::ErrorKind::QuotaExceeded;
        let reason = is_many.then_some(Unwatched::Limit);
        let lost = app.write(|tx| {
            let Some(trigger) = tx.find::<Trigger>(id)? else { return Ok(()) };
            skip(tx, &trigger)?;
            if trigger.watch_unavailable && trigger.watch_unavailable_reason == reason {
                return Ok(());
            }
            log!("trigger {id}: could not watch its project: {error}");
            note(tx, id, |trigger| (trigger.watch_unavailable, trigger.watch_unavailable_reason) = (true, reason))
        });
        if let Err(error) = lost {
            log!("trigger {id}: {error:?}");
        }
        sleep(if is_many { LATER } else { rest }).await;
        rest = LATER.min(rest * 2);
    }
}

/// Tells what changes, for as long as it can.
async fn listen(
    app: &'static App,
    id: TriggerId,
    what: &What,
    rest: &mut Duration,
) -> io::Result<std::convert::Infallible> {
    let Root { folder, real } = what.root.clone();
    let seen = Arc::new(Seen::of(&real, &what.patterns));
    let (enters, at) = (seen.clone(), real.clone());
    let opened = spawn_blocking(move || {
        let known = identity(&at)?;
        let tree = Tree::open(&at, Box::new(move |folder| enters.enters(folder)), FOLDERS)?;
        Ok::<_, io::Error>((tree, known))
    });
    let (mut tree, known) = opened.await??;
    let is_same =
        || folder.canonicalize().is_ok_and(|now| now == real) && identity(&real).is_ok_and(|now| now == known);
    if !is_same() {
        return Err(io::Error::other("another folder took its place"));
    }
    *rest = SOON;
    let ready = |tx: &mut Tx| match tx.find::<Trigger>(id)? {
        Some(trigger) if trigger.watch_unavailable => {
            note(tx, id, |trigger| (trigger.watch_unavailable, trigger.watch_unavailable_reason) = (false, None))
        }
        _ => Ok(()),
    };
    app.write(ready).map_err(said)?;
    loop {
        let mut batch = Batch::default();
        batch.add(app, id, what.project, &seen, tree.next().await?).map_err(said)?;
        if batch.paths.is_empty() {
            continue;
        }
        let until = Instant::now() + what.debounce;
        while let Ok(more) = timeout_at(until, tree.next()).await {
            batch.add(app, id, what.project, &seen, more?).map_err(said)?;
        }
        if !is_same() {
            return Err(io::Error::other("another folder took its place"));
        }
        let Batch { paths, more } = batch;
        let event = Event::File { paths: paths.into_iter().collect(), more: more.len() };
        app.write(|tx| match tx.find::<Trigger>(id)? {
            Some(trigger) if may_wake(tx, &trigger)? => caught(tx, &trigger, event, vec![]).map(drop),
            _ => Ok(()),
        })
        .map_err(said)?;
    }
}

fn said(error: crate::Error) -> io::Error {
    io::Error::other(format!("{error:?}"))
}

#[derive(Default)]
struct Batch {
    paths: BTreeSet<String>,
    more: HashSet<String>,
}

impl Batch {
    fn add(
        &mut self,
        app: &'static App,
        id: TriggerId,
        project: ProjectId,
        seen: &Seen,
        paths: Vec<String>,
    ) -> Result<()> {
        let mut new = paths.into_iter().filter(|path| seen.holds(path)).peekable();
        // What a mochi writes itself, in the turn that such a change began, would wake it for ever.
        if new.peek().is_none() || app.read(|view| is_its_own(view, id, project))? {
            return Ok(());
        }
        for path in new.filter(|path| !self.paths.contains(path)).collect::<Vec<_>>() {
            if self.paths.len() < PATHS {
                self.paths.insert(path)
            } else {
                self.more.insert(path)
            };
        }
        Ok(())
    }
}

fn is_its_own(db: &Db, id: TriggerId, project: ProjectId) -> Result<bool> {
    let Some(trigger) = db.find::<Trigger>(id)? else { return Ok(true) };
    for other in super::of(db, trigger.own.agent_id)? {
        if !matches!(other.own.source, Source::File { project_id, .. } if project_id == project) {
            continue;
        }
        let turn = Held::of(db, other.id)?.turn.map(|turn| db.find::<Turn>(turn)).transpose()?.flatten();
        if turn.is_some_and(|turn| matches!(turn.status, TurnStatus::Queued | TurnStatus::Running)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Which files count.
struct Seen {
    globs: Vec<Glob>,
    /// The names of files and folders that never do, in small letters.
    ignored: HashSet<String>,
}

impl Seen {
    fn of(root: &Path, patterns: &[String]) -> Self {
        let globs: Vec<_> = patterns.iter().map(|pattern| Glob::of(pattern)).collect();
        let named: HashSet<_> = globs.iter().flat_map(Glob::names).map(str::to_lowercase).collect();
        let written = WRITTEN.iter().map(|name| name.to_string());
        let others = written.chain(ignored(root)).filter(|name| !named.contains(name));
        let ignored = others.chain(NEVER.iter().map(|name| name.to_string())).collect();
        Self { globs, ignored }
    }

    fn is_ignored(&self, path: &str) -> bool {
        path.split('/').any(|name| self.ignored.contains(&name.to_lowercase()))
    }

    fn enters(&self, folder: &str) -> bool {
        let name = folder.rsplit('/').next().unwrap_or_default();
        !self.is_ignored(name) && (self.globs.is_empty() || self.globs.iter().any(|glob| glob.enters(folder)))
    }

    fn holds(&self, path: &str) -> bool {
        !self.is_ignored(path) && (self.globs.is_empty() || self.globs.iter().any(|glob| glob.holds(path)))
    }
}

/// The plain names in what Git ignores there. Never through a link, which may lead to a pipe or out of the project.
fn ignored(root: &Path) -> Vec<String> {
    let path = root.join(".gitignore");
    let mut said = vec![];
    if fs::symlink_metadata(&path).is_ok_and(|found| found.is_file())
        && let Ok(file) = fs::File::open(path)
    {
        let _ = file.take(LONGEST_IGNORE).read_to_end(&mut said);
    }
    let names = String::from_utf8_lossy(&said);
    let names = names.lines().map(str::trim).filter(|line| !line.starts_with(['#', '!'])).map(|line| {
        let line = line.strip_prefix('/').unwrap_or(line);
        line.strip_suffix('/').unwrap_or(line).to_lowercase()
    });
    names.filter(|name| !name.is_empty() && !name.contains(['*', '?', '[', ']', '\\', '/'])).collect()
}
