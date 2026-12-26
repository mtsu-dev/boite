//! Keeps what the apps show of their sources true, whether somebody looks or not, and says when a pinned one comes and
//! goes with its conversation.

use super::{Change, all, is_there, part, set_part, sources, tell};
use crate::{
    App,
    error::{Result, log},
    settings::settings,
    store::Db,
};
use api::{
    PanelAppId, PanelSourceId,
    panel_apps::{Source, SourceSpec, Summary},
    projects::Project,
    threads::Thread,
};
use host::{
    Tree,
    task::{Task, spawn_blocking},
};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    pin::pin,
    time::Duration,
};
use tokio::{
    sync::Notify,
    time::{Instant, sleep, sleep_until, timeout},
};

/// How often each is read.
const EVERY: Duration = Duration::from_secs(60);
/// The same of a file whose changes the system does not tell.
const UNHEARD: Duration = Duration::from_secs(5);
/// Whoever writes a file may write more than once.
const SETTLED: Duration = Duration::from_millis(100);
/// And one that never rests is read no more often than that.
const AT_LEAST: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Live {
    rung: Notify,
    /// The apps there are, and whether each was there for others when last looked at.
    known: Mutex<HashMap<PanelAppId, bool>>,
}

impl Live {
    /// Something of them changed.
    pub fn ring(&self) {
        self.rung.notify_waiters();
    }

    /// A conversation or a project changed. Nobody looks when there is no app.
    pub fn stir(&self) {
        if !self.known.lock().is_empty() {
            self.ring();
        }
    }
}

/// An allowed source.
struct Followed {
    /// When it is read next.
    next: Instant,
    /// The file it is, and what reads it as soon as it changes.
    file: Option<(PathBuf, Task<()>)>,
}

impl Drop for Followed {
    fn drop(&mut self) {
        if let Some((_, hears)) = &self.file {
            hears.abort();
        }
    }
}

pub fn start(app: &'static App) {
    host::task::spawn(async move {
        let mut followed = HashMap::new();
        loop {
            // Before looking, so that a change right after is heard.
            let mut rung = pin!(app.panel_apps.rung.notified());
            rung.as_mut().enable();
            if let Err(error) = look(app, &mut followed) {
                log!("the panel apps: {}", error.problem().message);
                // What was due still is, and would be looked at again at once.
                followed.values_mut().for_each(|one| one.next = Instant::now() + EVERY);
            }
            match followed.values().map(|one| one.next).min() {
                Some(next) => tokio::select! {
                    () = rung => {}
                    () = sleep_until(next) => {}
                },
                None => rung.await,
            }
        }
    });
}

/// Reads what is due, each on its own, and gives the rest its time.
fn look(app: &'static App, followed: &mut HashMap<PanelSourceId, Followed>) -> Result<()> {
    let db = app.store.reader()?;
    let is_on = settings(&db)?.panel_apps;
    let (apps, now) = (if is_on { all(&db)? } else { vec![] }, Instant::now());
    let mut wanted = HashSet::new();
    for one in &apps {
        let is_there = is_there(&db, one)?;
        let before = app.panel_apps.known.lock().insert(one.id, is_there);
        if before.is_some_and(|before| before != is_there) {
            app.write(|tx| {
                tell(tx, one, if is_there { Change::Update } else { Change::Remove });
                Ok(())
            })?;
        }
        if !is_there {
            continue;
        }
        for source in part::<Vec<Source>>(&db, "sources", one.id)?.into_iter().filter(|source| source.approved) {
            let file = place(&db, one, &source.spec)?;
            if followed.get(&source.id).is_some_and(|known| known.file.as_ref().map(|(at, _)| at) != file.as_ref()) {
                followed.remove(&source.id);
            }
            let known = followed.entry(source.id).or_insert_with(|| match file {
                None => Followed { next: now, file: None },
                Some(at) => {
                    let hears = host::task::spawn(hear(app, one.clone(), source.clone(), at.clone()));
                    Followed { next: now + EVERY, file: Some((at, hears)) }
                }
            });
            if known.next <= now || source.spec == SourceSpec::Thread {
                known.next = now + EVERY;
                host::task::spawn(refresh(app, one.clone(), source.clone()));
            }
            wanted.insert(source.id);
        }
    }
    app.panel_apps.known.lock().retain(|id, _| apps.iter().any(|one| one.id == *id));
    followed.retain(|id, _| wanted.contains(id));
    Ok(())
}

/// Where the file of a source is, when it is one.
fn place(db: &Db, one: &Summary, spec: &SourceSpec) -> Result<Option<PathBuf>> {
    let SourceSpec::File { path } = spec else { return Ok(None) };
    let project = db.find::<Thread>(one.thread_id)?.and_then(|thread| thread.project_id);
    let project = project.map(|project| db.find::<Project>(project)).transpose()?.flatten();
    Ok(project.map(|project| Path::new(&project.path).join(path)))
}

/// Reads a file as soon as it changes, or often where the system does not tell.
async fn hear(app: &'static App, one: Summary, source: Source, at: PathBuf) {
    let (Some(folder), Some(name)) = (at.parent(), at.file_name()) else { return };
    loop {
        let (folder, file) = (folder.to_owned(), at.clone());
        let open = move || (Tree::open(&folder, Box::new(|_| false), 1), host::is_told(&file));
        let opened = spawn_blocking(open).await;
        // What came before was not heard.
        refresh(app, one.clone(), source.clone()).await;
        if let Ok((Ok(mut tree), is_told)) = opened {
            let most = if is_told { Duration::MAX } else { UNHEARD };
            loop {
                sleep(AT_LEAST).await;
                let changes = async {
                    while !tree.next().await?.iter().any(|path| Path::new(path) == name) {}
                    io::Result::Ok(())
                };
                match timeout(most, changes).await {
                    Ok(Ok(())) => sleep(SETTLED).await,
                    Ok(Err(_)) => break,
                    Err(_) => {}
                }
                refresh(app, one.clone(), source.clone()).await;
            }
        }
        sleep(UNHEARD).await;
    }
}

async fn refresh(app: &'static App, one: Summary, source: Source) {
    let read = sources::read(app, one.thread_id, &source.spec).await;
    let done = app.write(|tx| {
        if !settings(tx)?.panel_apps || !is_there(tx, &one)? {
            return Ok(());
        }
        let mut all: Vec<Source> = part(tx, "sources", one.id)?;
        let Some(kept) = all.iter_mut().find(|kept| kept.id == source.id && kept.approved) else { return Ok(()) };
        let next = Source { error: read.is_none().then(|| "unavailable".into()), value: read, ..kept.clone() };
        if *kept == next {
            return Ok(());
        }
        *kept = next;
        set_part(tx, "sources", one.id, &all)?;
        tell(tx, &one, Change::Data);
        Ok(())
    });
    if let Err(error) = done {
        log!("a source of a panel app: {}", error.problem().message);
    }
}
