//! What changed in the designs that somebody has open, without going through the core: an agent writes in their files
//! with its own tools, a person with an editor. So they are looked at each time a tool ends, and for as long as somebody
//! is at the conversation, each time their window says so.

use crate::{
    App,
    error::{Result, log},
};
use api::{
    Audience, ThreadId, Time,
    designs::{ROOT, Updated},
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::task::spawn_blocking;

/// When each design of a folder changed last, for the folders that somebody looked at.
#[derive(Default)]
pub struct Changes(HashMap<PathBuf, HashMap<String, SystemTime>>);

impl Changes {
    /// Somebody looks at the designs of a folder from here on.
    pub fn follow(&mut self, cwd: &Path) {
        if !self.0.contains_key(cwd) {
            self.0.insert(cwd.into(), dates(cwd));
        }
    }

    /// The core itself wrote a design, and tells it.
    pub fn wrote(&mut self, cwd: &Path, slug: &str) {
        let Some(known) = self.0.get_mut(cwd) else { return };
        let design = cwd.join(ROOT).join(slug);
        if design.exists() {
            known.insert(slug.into(), newest(&design, 3));
        } else {
            known.remove(slug);
        }
    }

    /// The designs of a folder that changed, came or left since the last look.
    fn since(&mut self, cwd: &Path) -> Vec<String> {
        let Some(known) = self.0.get_mut(cwd) else { return vec![] };
        let before = std::mem::replace(known, dates(cwd));
        let changed = known.iter().filter(|(slug, at)| before.get(*slug) != Some(at)).map(|(slug, _)| slug);
        let gone = before.keys().filter(|slug| !known.contains_key(*slug));
        changed.chain(gone).cloned().collect()
    }
}

fn dates(cwd: &Path) -> HashMap<String, SystemTime> {
    let designs = fs::read_dir(cwd.join(ROOT)).into_iter().flatten().flatten();
    designs.map(|design| (design.file_name().to_string_lossy().into_owned(), newest(&design.path(), 3))).collect()
}

/// The last date of a folder and of what is in it. A folder has a new one when something comes or leaves.
fn newest(path: &Path, depth: usize) -> SystemTime {
    let Ok(metadata) = path.symlink_metadata() else { return UNIX_EPOCH };
    let inside = if metadata.is_dir() && depth > 0 { fs::read_dir(path).ok() } else { None };
    let inside = inside.into_iter().flatten().flatten().map(|file| newest(&file.path(), depth - 1));
    inside.fold(metadata.modified().unwrap_or(UNIX_EPOCH), SystemTime::max)
}

/// Tells what changed on the disk until now.
pub fn catch_up(app: &'static App, changes: &mut Changes, cwd: &Path) -> Result<()> {
    changes.since(cwd).iter().try_for_each(|slug| tell(app, cwd, slug, Time::now(), true))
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
    let threads = "SELECT id FROM threads WHERE data ->> 'cwd' = ?1 AND NOT archived";
    let threads = app.read(|view| view.all(threads, [cwd.to_string_lossy()], |row| row.get(0)))?;
    let mut hub = app.hub.lock();
    for thread_id in threads {
        hub.emit(&Updated { thread_id, slug: slug.into(), at, disk: disk.then_some(true) });
    }
    Ok(())
}
