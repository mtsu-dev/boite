//! What each turn changed: a copy of the files before it and after it, for the person who takes it back.
//!
//! What [git itself](heads) did meanwhile stays, and so does everything when nobody can tell whose a change was: two
//! turns at once in a folder, or one that is no longer there.

mod back;
mod heads;
mod old;
#[cfg(all(test, unix))]
mod tests;

pub use back::{restored, rewind, undo};

use crate::{
    App,
    error::{Error, Result, log, refuse},
    git::Git,
    incognito,
    snapshot::{Change, PATIENCE, Repository, Snapshot, drop_store, held, refuse_vast},
    store::{Db, Row, Tx},
};
use api::{ThreadId, TurnId, threads::Thread};
use heads::{Brought, Head, brought};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{fs, task::spawn_blocking, time::timeout};

/// How many turns of a conversation keep theirs.
const KEPT: usize = 50;
/// How often the end of a turn is looked at while git moves.
const LOOKS: usize = 3;
/// Whose changes are they, when two agents work at once?
const SHARED: &str = "Two turns ran concurrently in this folder.";
/// A copy that takes longer than this and comes to nothing is not tried again before every prompt.
const TEDIOUS: Duration = Duration::from_secs(1);

#[derive(Debug, Serialize, Deserialize)]
struct Checkpoint {
    turn: TurnId,
    thread: ThreadId,
    /// The folder, and where git keeps the trees.
    root: PathBuf,
    store: PathBuf,
    before: Snapshot,
    after: Option<Snapshot>,
    /// Where git stood as the turn began. None outside of a repository, or where git did not say.
    #[serde(default)]
    head: Option<Head>,
    #[serde(default)]
    is_blind: bool,
    #[serde(default)]
    brought: Brought,
    /// Why nobody can take it back.
    #[serde(default)]
    reason: Option<String>,
}

impl Row for Checkpoint {
    const TABLE: &'static str = "checkpoints";
    const NAME: &'static str = "checkpoint";
    type Id = TurnId;

    fn id(&self) -> TurnId {
        self.turn
    }
}

impl Checkpoint {
    fn is_open(&self) -> bool {
        self.after.is_none() && self.reason.is_none()
    }

    /// The repository it was made in: the folder may be in another one since.
    async fn repository(&self, app: &App) -> Result<Repository> {
        repository_of(app, &self.root, &self.store).await
    }
}

/// Where the copies of a folder are that is in no repository. Those of an incognito conversation leave with its folder.
fn copies(app: &App, folder: &Path) -> PathBuf {
    let incognito = incognito::root(app);
    if folder.starts_with(&incognito) { incognito } else { app.dir.clone() }.join("copies")
}

/// An incognito conversation leaves nothing in a folder of the person.
fn has_none(app: &App, thread: &Thread) -> bool {
    thread.is_private() && !Path::new(&thread.cwd).starts_with(incognito::root(app))
}

async fn repository_of(app: &App, folder: &Path, store: &Path) -> Result<Repository> {
    if !fs::try_exists(folder).await? {
        refuse!("The working directory {} is not there any more.", folder.display());
    }
    let ours = copies(app, folder);
    let found =
        if store.starts_with(&ours) { Repository::own(folder, &ours).await? } else { Repository::open(folder).await? };
    if found.store != store {
        refuse!("The folder is in another repository now.");
    }
    Ok(found)
}

/// Where the copies of a folder go. One that git cannot read has some all the same, and the end of a turn says whether
/// they will do.
async fn repository_at(app: &App, folder: &Path, head: &Result<Option<Head>>) -> Result<Repository> {
    match head {
        Ok(Some(_)) => {
            refuse_vast(folder, &copies(app, folder), true)?;
            Repository::open(folder).await
        }
        Ok(None) | Err(_) => Repository::own(folder, &copies(app, folder)).await,
    }
}

/// The turns that work now on files of a folder. A repository inside another one has its own, but not one inside a folder
/// that is in none.
fn working(app: &App, db: &Db, root: &Path, store: &Path) -> Result<Vec<Checkpoint>> {
    let ours = copies(app, root);
    let running = "WHERE data ->> 'after' IS NULL AND id IN (SELECT id FROM turns WHERE status = 'running')";
    let mut running = db.rows::<Checkpoint>(running, [])?;
    running.retain(|other| {
        let near = other.root.starts_with(root) || root.starts_with(&other.root);
        near && (other.store == store || other.store.starts_with(&ours) || store.starts_with(&ours))
    });
    Ok(running)
}

/// Notes the files a turn starts from.
pub async fn before(app: &'static App, thread: &Thread, turn: TurnId) {
    let (root, started) = (PathBuf::from(&thread.cwd), Instant::now());
    if has_none(app, thread) || app.disks.heavy.lock().contains(&root) {
        return;
    }
    let noted = async {
        // One that was cut may not have been noted yet.
        let open =
            "SELECT id FROM checkpoints WHERE thread = ?1 AND data ->> 'after' IS NULL AND data ->> 'reason' IS NULL";
        for last in app.read(|view| view.all(open, [thread.id], |row| row.get::<_, TurnId>(0)))? {
            after(app, last).await;
        }
        let head = Head::read(&root).await;
        let repository = repository_at(app, &root, &head).await?;
        let _alone = app.repositories.lock(repository.store.clone()).await;
        let before = repository.snapshot().await?;
        let (root, store) = (root.clone(), repository.store);
        app.write(|tx| {
            let mut reason = None;
            for other in working(tx.app, tx, &root, &store)? {
                reason = Some(SHARED.to_owned());
                tx.put(&Checkpoint { reason: reason.clone(), ..other })?;
            }
            let (thread, is_blind, head) = (thread.id, head.is_err(), head.ok().flatten());
            let brought = Brought::default();
            tx.put(&Checkpoint { turn, thread, root, store, before, after: None, head, is_blind, brought, reason })
        })
    };
    let noted = timeout(PATIENCE, noted).await.unwrap_or_else(|late| Err(late.into()));
    if let Err(error) = noted {
        log!("checkpoint: {error:?}");
        if started.elapsed() > TEDIOUS {
            app.disks.heavy.lock().insert(root);
        }
    }
}

/// Notes the files a turn ends with, before anybody hears of its end: what the person does next is not its work.
pub async fn after(app: &'static App, turn: TurnId) {
    let noted = async {
        let Some(open) = app.read(|view| view.find::<Checkpoint>(turn))?.filter(Checkpoint::is_open) else {
            return Ok(());
        };
        let ended = timeout(PATIENCE, end_of(app, &open)).await.unwrap_or_else(|late| Err(late.into()));
        app.write(|tx| {
            // The conversation may be gone.
            let Some(open) = tx.find::<Checkpoint>(turn)?.filter(Checkpoint::is_open) else { return Ok(()) };
            tx.put(&match ended {
                Ok((after, brought)) => Checkpoint { after: Some(after), brought, ..open },
                Err(error) => {
                    log!("checkpoint: {error:?}");
                    Checkpoint { reason: Some(error.problem().message), ..open }
                }
            })
        })?;
        tokio::spawn(async move { tidy(app, &open).await.unwrap_or_else(|error| log!("checkpoint: {error:?}")) });
        Ok(())
    };
    noted.await.unwrap_or_else(|error: Error| log!("checkpoint: {error:?}"));
}

/// A turn that seemed over goes on: it has another end.
pub fn reopen(tx: &mut Tx, turn: TurnId) -> Result<()> {
    if let Some(noted) = tx.find::<Checkpoint>(turn)?.filter(|noted| noted.after.is_some()) {
        tx.put(&Checkpoint { after: None, brought: Brought::default(), ..noted })?;
    }
    Ok(())
}

async fn end_of(app: &App, open: &Checkpoint) -> Result<(Snapshot, Brought)> {
    let repository = open.repository(app).await?;
    let _alone = app.repositories.lock(repository.store.clone()).await;
    end_in(&repository, Head::read(&open.root).await, open).await
}

async fn end_in(
    repository: &Repository,
    mut head: Result<Option<Head>>,
    open: &Checkpoint,
) -> Result<(Snapshot, Brought)> {
    let mut looks = 0;
    let after = loop {
        let after = repository.snapshot().await?;
        let Ok(known) = &head else { break after };
        let now = Head::read(&open.root).await?;
        if now == *known {
            break after;
        }
        // The branch gets its name from the first message at any moment, and something that was left to run may pull.
        looks += 1;
        if looks == LOOKS {
            refuse!("Git moved while the files of the turn were read.");
        }
        head = Ok(now);
    };
    let (before, head) = match (&open.head, head) {
        (None, Ok(None)) => return Ok((after, Brought::default())),
        (None, Err(_)) if open.is_blind => return Ok((after, Brought::default())),
        (None, Ok(Some(_))) if open.is_blind => refuse!("Git did not say where this folder stood as the turn began."),
        // Made during the turn.
        (None, Ok(Some(head))) => (head.before_any(), head),
        (Some(before), Ok(Some(head))) => (before.clone(), head),
        (Some(_), Ok(None)) => refuse!("The folder is in no repository any more."),
        (_, Err(error)) => return Err(error),
    };
    let changed = changed(repository, &open.before, &after).await?;
    let brought = brought(repository, (&before, &head), &after.tree, &changed).await?;
    Ok((after, brought))
}

/// What changed between two moments, by name. Nothing can be done to a file that has no copy.
async fn changed(
    repository: &Repository,
    before: &Snapshot,
    after: &Snapshot,
) -> Result<HashMap<String, Option<Change>>> {
    let changes = repository.changes(&before.tree, &after.tree).await?.into_iter();
    let mut changed: HashMap<_, _> = changes
        .map(|change| {
            let name = String::from_utf8_lossy(&change.path).into_owned();
            let endings = after.endings.contains(&name);
            (name, Some(Change { endings, ..change }))
        })
        .collect();
    let marked = before.large.keys().chain(after.large.keys());
    let marked = marked.filter(|name| before.large.get(*name) != after.large.get(*name));
    changed.extend(marked.map(|name| (name.clone(), None)));
    Ok(changed)
}

/// Whether some turns changed a file in one of these folders, as far as their copies tell.
pub async fn touched(app: &'static App, turns: &[TurnId], folders: &[PathBuf]) -> Result<bool> {
    let real = |folder: &Path| host::real(folder).unwrap_or_else(|_| folder.into());
    let folders: Vec<_> = folders.iter().map(|folder| real(folder)).collect();
    for turn in turns {
        let Some(noted) = app.read(|view| view.find::<Checkpoint>(*turn))? else { continue };
        let Some(after) = &noted.after else { continue };
        let changed = changed(&noted.repository(app).await?, &noted.before, after).await?;
        let root = real(&noted.root);
        if changed.keys().any(|name| folders.iter().any(|folder| root.join(name).starts_with(folder))) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Lets go of what is older than the turns that are kept, and has git keep the rest.
async fn tidy(app: &'static App, last: &Checkpoint) -> Result<()> {
    let repository = last.repository(app).await?;
    let _alone = app.repositories.lock(repository.store.clone()).await;
    let kept = app.write(|tx| {
        let old = "DELETE FROM checkpoints WHERE thread = ?1 AND rowid NOT IN
                     (SELECT rowid FROM checkpoints WHERE thread = ?1 ORDER BY rowid DESC LIMIT ?2)";
        tx.execute(old, (last.thread, KEPT as i64))?;
        tx.rows::<Checkpoint>("WHERE thread = ?1 ORDER BY rowid", [last.thread])
    })?;
    let mut trees = vec![];
    for Checkpoint { before, after, .. } in kept.into_iter().filter(|kept| kept.store == repository.store) {
        trees.extend([Some(before), after].into_iter().flatten().map(|snapshot| snapshot.tree));
    }
    repository.hold(last.thread, &trees).await
}

/// The conversation goes from the trash, or was put away long ago: its trees go.
pub fn forget(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    // The project has the refs of all its worktrees, and is there when they are not.
    let sql = "SELECT store FROM checkpoints WHERE thread = ?1
               UNION SELECT projects.data ->> 'path' FROM trash JOIN projects ON projects.id = trash.data ->> 'projectId'
                      WHERE trash.id = ?1";
    let stores = tx.all(sql, [thread], |row| row.get::<_, String>(0))?;
    tx.execute("DELETE FROM checkpoints WHERE thread = ?1", [thread])?;
    tx.then(move |app| {
        tokio::spawn(async move {
            // Most have nothing there.
            let _ = spawn_blocking(move || old::forget(&app.dir, thread)).await;
            for store in stores {
                let _ = Git::at(store).run(["update-ref", "-d", &held(thread)]).await;
            }
            for kept in [app.dir.clone(), incognito::root(app)] {
                let Ok(mut ours) = fs::read_dir(kept.join("copies")).await else { continue };
                while let Ok(Some(store)) = ours.next_entry().await.map(|entry| entry.map(|entry| entry.path())) {
                    let used = "SELECT id FROM checkpoints WHERE store = ?1 LIMIT 1";
                    if let Ok(None::<String>) = app.read(|view| view.one(used, [store.to_string_lossy()])) {
                        drop_store(&store).await;
                    }
                }
            }
        });
    });
    Ok(())
}
