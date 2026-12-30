//! What each turn changed: a copy of the files before it and after it, for the person who takes it back.
//!
//! The one after it is made once the turn is over, and nobody waits for it but [who works there next](settle). The journal
//! has a turn whose files are not noted yet as one that is over with nothing after it. What somebody [wrote since](since)
//! is not its work, however late the copy comes: a core that was killed makes it as it [starts again](recover).
//!
//! What [git itself](heads) did meanwhile stays, and so does everything when nobody can tell whose a change was: two
//! turns at once in a folder, or one that is no longer there.

mod back;
mod heads;
#[cfg(test)]
mod moved;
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
    store::{Db, Document, Row, Tx},
};
use api::{ThreadId, Time, TurnId, threads::Thread, turns::Turn};
use heads::{Brought, Head, brought};
use host::task::{spawn, spawn_blocking};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{fs, join, time::timeout};

/// How many turns of a conversation keep theirs.
const KEPT: usize = 50;
/// The turns that are over and whose files nobody noted yet: of the last that began, for the others were noted long ago.
const LEFT: &str = "WHERE rowid > (SELECT max(rowid) FROM checkpoints) - 200
                      AND data ->> 'after' IS NULL AND data ->> 'reason' IS NULL
                      AND id NOT IN (SELECT id FROM turns WHERE status = 'running')";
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

/// The turns of a conversation that went ahead of their copy. While there is one, the calls of its agent wait.
#[derive(Default, Serialize, Deserialize)]
pub struct Copying(Vec<TurnId>);

impl Document for Copying {
    const NAME: &'static str = "copying";
    type Id = ThreadId;
}

impl Copying {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn begin(tx: &mut Tx, thread: ThreadId, turn: TurnId) -> Result<()> {
        let mut copying = Self::of(tx, thread)?;
        if !copying.0.contains(&turn) {
            copying.0.push(turn);
        }
        copying.put(tx, thread)
    }

    pub fn end(tx: &mut Tx, thread: ThreadId, turn: TurnId) -> Result<()> {
        let mut copying = Self::of(tx, thread)?;
        copying.0.retain(|other| *other != turn);
        if copying.0.is_empty() { Self::forget(tx, thread) } else { copying.put(tx, thread) }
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
        refuse!(
            { "says": "files-folder-gone", "folder": folder.display().to_string() },
            "The working directory {} is not there any more.",
            folder.display()
        );
    }
    let ours = copies(app, folder);
    let found =
        if store.starts_with(&ours) { Repository::own(folder, &ours).await? } else { Repository::open(folder).await? };
    if found.store != store {
        refuse!({ "says": "files-repository-changed" }, "The folder is in another repository now.");
    }
    Ok(found)
}

/// Where git stands in a folder, and where the copies of its files go. One that git cannot read has some all the same,
/// and the end of a turn says whether they will do.
async fn place(app: &App, folder: &Path) -> (Result<Option<Head>>, Result<Repository>) {
    let copies = copies(app, folder);
    if let Err(refused) = refuse_vast(folder, &copies, true) {
        return (Head::read(folder).await, Err(refused));
    }
    let (head, theirs) = join!(Head::read(folder), Repository::open(folder));
    let repository = match head {
        Ok(Some(_)) => theirs,
        Ok(None) | Err(_) => Repository::own(folder, &copies).await,
    };
    (head, repository)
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

/// Notes the files a turn starts from. One that is over by now went ahead of this, and its calls did not: it left them as
/// they are.
pub async fn before(app: &'static App, thread: &Thread, turn: TurnId) {
    let root = PathBuf::from(&thread.cwd);
    if has_none(app, thread) || app.disks.heavy.lock().contains(&root) {
        return;
    }
    // What others still do there has its own time, and says nothing of how long this one takes.
    let came = Instant::now();
    match timeout(PATIENCE, settle(app, &root)).await {
        Ok(settled) => settled.unwrap_or_else(|error| log!("checkpoint: {error:?}")),
        Err(_) => return log!("checkpoint: none of this turn: those before it are not done"),
    }
    let (patience, mut spent) = (PATIENCE.saturating_sub(came.elapsed()), Duration::ZERO);
    let noted = async {
        let started = Instant::now();
        let placed = timeout(PATIENCE, place(app, &root)).await;
        spent = started.elapsed();
        let (head, repository) = placed?;
        let repository = repository?;
        // Another folder of the same repository may be copied now.
        let alone = timeout(patience, app.repositories.lock(repository.store.clone())).await;
        let _alone = alone.inspect_err(|_| spent = Duration::ZERO)?;
        let started = Instant::now();
        let before = timeout(PATIENCE.saturating_sub(spent), repository.snapshot()).await;
        spent += started.elapsed();
        let before = before??;
        let (root, store) = (root.clone(), repository.store);
        let late = app.write(|tx| {
            let Some(now) = tx.find::<Turn>(turn)? else { return Ok(None) };
            let (is_over, mut reason) = (now.finished_at.is_some(), None);
            if is_over && tx.find::<Checkpoint>(turn)?.is_some() {
                return Ok(None);
            }
            let after = is_over.then(|| before.clone());
            let others = if is_over { vec![] } else { working(tx.app, tx, &root, &store)? };
            for other in others.into_iter().filter(|other| other.turn != turn) {
                reason = Some(SHARED.to_owned());
                tx.put(&Checkpoint { reason: reason.clone(), ..other })?;
            }
            let (thread, is_blind, head) = (thread.id, head.is_err(), head.ok().flatten());
            let brought = Brought::default();
            let noted = Checkpoint { turn, thread, root, store, before, after, head, is_blind, brought, reason };
            tx.put(&noted)?;
            Ok(is_over.then_some(noted))
        })?;
        late.into_iter().for_each(|late| keep(app, late));
        Ok(())
    };
    let noted: Result<()> = noted.await;
    if let Err(error) = noted {
        log!("checkpoint: {error:?}");
        if spent > TEDIOUS {
            app.disks.heavy.lock().insert(root);
        }
    }
}

/// Notes what the turns that are over left in a folder, before somebody else works there or it goes.
pub async fn settle(app: &'static App, folder: &Path) -> Result<()> {
    let is_near = |left: &Checkpoint| left.root.starts_with(folder) || folder.starts_with(&left.root);
    for left in app.read(|view| view.rows::<Checkpoint>(LEFT, []))?.into_iter().filter(is_near) {
        after(app, left.turn).await;
    }
    Ok(())
}

/// Notes what the core before this one had no time to.
pub fn recover(app: &'static App) -> Result<()> {
    for left in app.read(|view| view.rows::<Checkpoint>(LEFT, []))? {
        spawn(after(app, left.turn));
    }
    Ok(())
}

/// Notes the files that a turn left, once it is over.
pub async fn after(app: &'static App, turn: TurnId) {
    let left = |db: &Db| {
        let over =
            db.find::<Turn>(turn)?.and_then(|turn| Some((turn.started_at.unwrap_or(Time(0)), turn.finished_at?)));
        Ok(db.find::<Checkpoint>(turn)?.filter(Checkpoint::is_open).zip(over))
    };
    let noted = async {
        let Some((open, _)) = app.read(|view| left(view))? else { return Ok(()) };
        let _alone = app.repositories.lock(open.store).await;
        // Whoever was here before may have done it.
        let Some((open, over)) = app.read(|view| left(view))? else { return Ok(()) };
        let ended = timeout(PATIENCE, end_of(app, &open, over)).await.unwrap_or_else(|late| Err(late.into()));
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
        keep(app, open);
        Ok(())
    };
    noted.await.unwrap_or_else(|error: Error| log!("checkpoint: {error:?}"));
}

async fn end_of(app: &App, open: &Checkpoint, turn: (Time, Time)) -> Result<(Snapshot, Brought)> {
    let (repository, head) = join!(open.repository(app), Head::read(&open.root));
    end_in(&repository?, head, open, turn).await
}

async fn end_in(
    repository: &Repository,
    mut head: Result<Option<Head>>,
    open: &Checkpoint,
    (began, over): (Time, Time),
) -> Result<(Snapshot, Brought)> {
    let mut looks = 0;
    let (after, changed) = loop {
        let after = repository.snapshot().await?;
        let (now, changed) = join!(Head::read(&open.root), changed(repository, &open.before, &after));
        let Ok(known) = &head else { break (after, changed) };
        let now = now?;
        if now == *known {
            break (after, changed);
        }
        // The branch gets its name from the first message at any moment, and something that was left to run may pull.
        looks += 1;
        if looks == LOOKS {
            refuse!({ "says": "git-moved" }, "Git moved while the files of the turn were read.");
        }
        head = Ok(now);
    };
    let changed = changed?;
    let known = if changed.is_empty() { HashSet::new() } else { repository.folders(&open.before.tree).await? };
    let since = since(&open.root, (began, over), changed.keys().cloned().collect(), known).await?;
    let (before, head) = match (&open.head, head) {
        (None, Ok(None)) => return Ok((after, Brought::default().and(since))),
        (None, Err(_)) if open.is_blind => return Ok((after, Brought::default().and(since))),
        (None, Ok(Some(_))) if open.is_blind => refuse!(
            { "says": "git-start" },
            "Git did not say where this folder stood as the turn began."
        ),
        // Made during the turn.
        (None, Ok(Some(head))) => (head.before_any(), head),
        (Some(before), Ok(Some(head))) => (before.clone(), head),
        (Some(_), Ok(None)) => refuse!({ "says": "files-no-repository" }, "The folder is in no repository any more."),
        (_, Err(error)) => return Err(error),
    };
    let brought = brought(repository, (&before, &head), &after.tree, &changed).await?;
    Ok((after, brought.and(since)))
}

/// Which files of a folder somebody wrote or moved there since a turn was over. One that is gone went when what held it
/// was written. `known` are the folders that were there as the turn began.
async fn since(
    root: &Path,
    (began, over): (Time, Time),
    names: Vec<String>,
    known: HashSet<PathBuf>,
) -> Result<HashSet<String>> {
    let root = root.to_owned();
    let since = move || {
        let now = Time::now();
        let is_since = |name: &String| {
            let name = root.join(name);
            let mut there = name.ancestors().filter_map(|path| Some((path, host::look(path).ok()?)));
            let Some((_, it)) = there.next() else { return false };
            // What is moved or copied there keeps the time it was written at. One from later than now has the time of
            // another machine, which says nothing.
            let is_since = |at: i128| (i128::from(over.0) + 1..=i128::from(now.0)).contains(&(at / 1_000_000));
            if is_since(it.written) || is_since(it.changed) {
                return true;
            }
            // What comes with a folder keeps its times, and the folder alone says when. One the turn did nothing to
            // came with it. Where the turn, or somebody meanwhile, did, it may have come all the same: with a folder
            // that was moved and not written to, or that was not there before and may be the turn's own as well.
            let mut folders = there.take_while(|(path, _)| path.starts_with(&root) && *path != root);
            let is_older = it.changed / 1_000_000 < i128::from(began.0);
            folders.any(|(path, folder)| {
                let is_known = || path.strip_prefix(&root).is_ok_and(|path| known.contains(path));
                is_since(folder.changed) && (is_older || !is_since(folder.written) || !is_known())
            })
        };
        names.into_iter().filter(is_since).collect()
    };
    Ok(spawn_blocking(since).await?)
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

fn keep(app: &'static App, last: Checkpoint) {
    spawn(async move { tidy(app, &last).await.unwrap_or_else(|error| log!("checkpoint: {error:?}")) });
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
        spawn(async move {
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
