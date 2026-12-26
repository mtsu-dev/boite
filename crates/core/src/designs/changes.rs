//! What changed in the designs that somebody has open, without going through the core: an agent writes in their files
//! with its own tools, a person with an editor. The system tells of it for as long as somebody is at a conversation of
//! that folder. Where it cannot, they are looked at each time a tool ends, and each time a window says so.

use crate::{
    App,
    error::{Result, log},
    files,
};
use api::{
    Audience, ThreadId, Time,
    designs::{ROOT, Updated},
};
use host::{Tree, task::spawn_blocking};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{select, time::sleep};

/// The folders that all the designs of a conversation have, at most.
const FOLDERS: usize = 1024;
/// Whoever writes a page may write more than once.
const SETTLED: Duration = Duration::from_millis(100);

/// The folders whose designs somebody looked at.
#[derive(Default)]
pub struct Changes(HashMap<PathBuf, Known>);

#[derive(Default)]
struct Known {
    designs: HashMap<String, State>,
    /// The system tells what changes.
    is_heard: bool,
}

/// When a design changed last, and how long all its files are together: two writes may have one date.
type State = (SystemTime, u64);

impl Changes {
    /// Somebody looks at the designs of a folder from here on.
    pub fn follow(&mut self, app: &'static App, cwd: &Path) {
        self.0.entry(cwd.into()).or_insert_with(|| Known { designs: states(cwd), is_heard: false });
        self.hear(app, cwd);
    }

    /// Has the system tell what changes, once there is a folder of designs.
    fn hear(&mut self, app: &'static App, cwd: &Path) {
        if let Some(known) = self.0.get_mut(cwd).filter(|known| !known.is_heard && root(cwd).is_some()) {
            known.is_heard = true;
            host::task::spawn(hear(app, cwd.into()));
        }
    }

    /// The core itself wrote a design, and tells it.
    pub fn wrote(&mut self, app: &'static App, cwd: &Path, slug: &str) {
        let Some(known) = self.0.get_mut(cwd) else { return };
        let design = cwd.join(ROOT).join(slug);
        if design.exists() {
            known.designs.insert(slug.into(), state(&design, 3));
        } else {
            known.designs.remove(slug);
        }
        self.hear(app, cwd);
    }

    /// The designs of a folder that changed, came or left since the last look.
    fn since(&mut self, cwd: &Path) -> Vec<String> {
        let Some(known) = self.0.get_mut(cwd) else { return vec![] };
        let before = std::mem::replace(&mut known.designs, states(cwd));
        let now = &known.designs;
        let changed = now.iter().filter(|(slug, state)| before.get(*slug) != Some(state)).map(|(slug, _)| slug);
        let gone = before.keys().filter(|slug| !now.contains_key(*slug));
        changed.chain(gone).cloned().collect()
    }
}

/// Where the designs of a folder are, once there are some.
fn root(cwd: &Path) -> Option<PathBuf> {
    files::inside(cwd, ROOT).ok().map(|found| found.absolute).filter(|root| root.is_dir())
}

fn states(cwd: &Path) -> HashMap<String, State> {
    let designs = fs::read_dir(cwd.join(ROOT)).into_iter().flatten().flatten();
    designs.map(|design| (design.file_name().to_string_lossy().into_owned(), state(&design.path(), 3))).collect()
}

/// That of a folder and of what is in it. A folder has a new date when something comes or leaves.
fn state(path: &Path, depth: usize) -> State {
    let Ok(metadata) = path.symlink_metadata() else { return (UNIX_EPOCH, 0) };
    let inside = if metadata.is_dir() && depth > 0 { fs::read_dir(path).ok() } else { None };
    let inside = inside.into_iter().flatten().flatten().map(|file| state(&file.path(), depth - 1));
    let own = (metadata.modified().unwrap_or(UNIX_EPOCH), metadata.len());
    inside.fold(own, |(newest, length), (at, more)| (newest.max(at), length + more))
}

/// Tells of each change that the system hears of, until nobody has a conversation of this folder open.
async fn hear(app: &'static App, cwd: PathBuf) {
    let mut closed = app.hub.lock().closed.subscribe();
    loop {
        let at = cwd.clone();
        let opened = spawn_blocking(move || Some(Tree::open(&root(&at)?, Box::new(|_| true), FOLDERS))).await;
        let Ok(Some(Ok(mut tree))) = opened else {
            let mut known = app.designs.lock();
            // The folder may be gone, and there again by now. Where the system does not tell of it, it never will.
            if matches!(opened, Ok(None)) && root(&cwd).is_some() {
                continue;
            }
            known.changes.0.entry(cwd).and_modify(|known| known.is_heard = false);
            return;
        };
        let mut is_there = true;
        while is_there {
            // What came while it began was not heard either.
            caught_up(app, &cwd).await;
            select! {
                changed = tree.next() => {
                    is_there = changed.is_ok();
                    sleep(SETTLED).await;
                }
                _ = closed.changed() => if !is_open(app, &cwd) {
                    app.designs.lock().changes.0.remove(&cwd);
                    return;
                }
            }
        }
        caught_up(app, &cwd).await;
    }
}

async fn caught_up(app: &'static App, cwd: &Path) {
    let cwd = cwd.to_path_buf();
    let caught = spawn_blocking(move || catch_up(app, &mut app.designs.lock().changes, &cwd)).await;
    if let Ok(Err(error)) = caught {
        log!("designs: what changed on the disk could not be told: {error:?}");
    }
}

/// Whether a person has a conversation of this folder open.
fn is_open(app: &'static App, cwd: &Path) -> bool {
    let threads = threads(app, cwd).unwrap_or_default();
    let hub = app.hub.lock();
    threads.into_iter().any(|thread| hub.is_watched(Audience::Watchers(thread)))
}

fn threads(app: &'static App, cwd: &Path) -> Result<Vec<ThreadId>> {
    let threads = "SELECT id FROM threads WHERE data ->> 'cwd' = ?1 AND NOT archived";
    app.read(|view| view.all(threads, [cwd.to_string_lossy()], |row| row.get(0)))
}

/// Tells what changed on the disk until now.
pub fn catch_up(app: &'static App, changes: &mut Changes, cwd: &Path) -> Result<()> {
    let changed = changes.since(cwd);
    changes.hear(app, cwd);
    changed.iter().try_for_each(|slug| tell(app, cwd, slug, Time::now(), true))
}

/// Somebody else may have written: a tool of a conversation ended, or a person comes back to it from another program.
pub fn look(app: &'static App, thread: ThreadId) {
    if !app.hub.lock().is_watched(Audience::Watchers(thread)) {
        return;
    }
    spawn_blocking(move || {
        let looked = || -> Result<()> {
            let cwd =
                app.read(|view| view.one::<String>("SELECT data ->> 'cwd' FROM threads WHERE id = ?1", [thread]))?;
            catch_up(app, &mut app.designs.lock().changes, Path::new(&cwd.unwrap_or_default()))
        };
        if let Err(error) = looked() {
            log!("designs: what changed on the disk could not be told: {error:?}");
        }
    });
}

/// Tells of a design wherever it may be open: other conversations may work in the same folder.
pub fn tell(app: &'static App, cwd: &Path, slug: &str, at: Time, disk: bool) -> Result<()> {
    let threads = threads(app, cwd)?;
    let mut hub = app.hub.lock();
    for thread_id in threads {
        hub.emit(&Updated { thread_id, slug: slug.into(), at, disk: disk.then_some(true) });
    }
    Ok(())
}
