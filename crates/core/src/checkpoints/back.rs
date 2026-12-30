//! Taking the files of some turns back, all of them or none.

use super::{
    Checkpoint, Copying, KEPT, after, before, changed, copies, has_none,
    heads::{Brought, Head},
    old::{self, Old},
    place, repository_of, working,
};
use crate::{
    App,
    error::{Error, Result, refuse},
    snapshot::{CONFLICT, Change, LARGE, Repository, Snapshot, Undo, conflict, refuse_vast},
    store::Document,
};
use api::{
    Problem, TurnId,
    branches::{Files, FilesStatus, GitFiles},
    threads::Thread,
};
use serde_json::json;
use std::{
    collections::{BTreeMap, btree_map::Entry},
    path::Path,
};
use tokio::fs;

/// How many files that stay are named.
const NAMED: usize = 20;
/// How a client knows that files stayed as they are because somebody else changes them.
const BUSY: &str = "busy";

/// Puts the files that some turns of a conversation changed, the oldest first, back as they were before them. Says what
/// became of them, nothing where an incognito one has no copy, and how to undo it. It is refused where that would lose
/// what somebody else did, and the files stay where nobody knows how. `inside` a turn, there is no copy.
pub async fn rewind(
    app: &'static App,
    thread: &Thread,
    turns: &[TurnId],
    inside: bool,
) -> Result<(Option<Files>, Option<Undo>)> {
    if has_none(app, thread) {
        return Ok((None, None));
    }
    let taken = async {
        if inside {
            refuse!({ "says": "files-middle" }, "There is no copy of the files from the middle of a turn.");
        }
        take_back(app, thread, turns).await
    };
    match taken.await {
        Ok((undo, git)) => {
            let files = Files { git, ..undo.as_ref().map(restored).unwrap_or_default() };
            Ok((Some(files), undo))
        }
        Err(error) => {
            let Problem { message, data, .. } = error.problem();
            let reason = data.as_ref().and_then(|data| data["reason"].as_str());
            if reason == Some(CONFLICT) {
                return Err(error);
            }
            let busy = (reason == Some(BUSY)).then_some(true);
            let files = Files { status: FilesStatus::Unavailable, reason: Some(message), busy, ..Files::default() };
            Ok((Some(files), None))
        }
    }
}

pub fn restored(undo: &Undo) -> Files {
    Files { status: FilesStatus::Restored, count: undo.count, ..Files::default() }
}

pub(super) type Taken = (Option<Undo>, Option<GitFiles>);

async fn take_back(app: &'static App, thread: &Thread, turns: &[TurnId]) -> Result<Taken> {
    let folder = Path::new(&thread.cwd);
    if !fs::try_exists(folder).await? {
        refuse!(
            { "says": "files-folder-gone", "folder": folder.display().to_string() },
            "The working directory {} is not there any more.",
            folder.display()
        );
    }
    let Some(last) = turns.last() else { return Ok((None, None)) };
    // One that was quicker than its copy has none yet, and one that was cut this very moment is still being noted.
    let copying = app.read(|view| Copying::of(view, thread.id))?;
    for turn in turns.iter().filter(|turn| copying.0.contains(turn)) {
        before(app, thread, *turn).await;
    }
    after(app, *last).await;
    let noted = app.read(|view| turns.iter().map(|turn| view.find::<Checkpoint>(*turn)).collect::<Result<Vec<_>>>())?;
    // Those of the Boite before this one come first, and have theirs elsewhere.
    let older = &turns[..noted.iter().take_while(|noted| noted.is_none()).count()];
    let noted = noted.into_iter().skip(older.len()).collect::<Option<Vec<_>>>();
    let old = Old::read(old::folder(&app.dir, thread.id), folder, older).await?;
    let (Some(mut noted), Some(old)) = (noted, old) else {
        refuse_vast(folder, &copies(app, folder), matches!(Head::read(folder).await, Ok(Some(_))))?;
        refuse!(
            { "says": "files-no-copy", "max": KEPT },
            "These turns have no copy of the files they started from: the last {KEPT} of a conversation keep one."
        );
    };
    let repository = match noted.first() {
        Some(first) if first.root != folder => refuse!(
            { "says": "files-other-folder" },
            "The conversation works in another folder since these turns."
        ),
        Some(first) => first.repository(app).await?,
        None => place(app, folder).await.1?,
    };
    // Whatever begins to work here from now on waits for its own copy, so for this.
    let _alone = app.repositories.lock(repository.store.clone()).await;
    refuse_busy(app, &repository)?;
    if let Some(turn) = older.last() {
        noted.insert(0, old.checkpoint(&repository, thread.id, *turn).await?);
    }
    taken_back(&repository, &noted).await
}

fn refuse_busy(app: &'static App, repository: &Repository) -> Result<()> {
    let (root, store) = (&repository.root, &repository.store);
    let busy = app.read(|view| {
        // One whose folder is too large to have a copy works there as well.
        let here = "SELECT 1 FROM threads WHERE data ->> 'cwd' = ?1 AND data ->> 'status' IN ('running', 'waiting')";
        let is_here = view.one::<i64>(here, [root.to_string_lossy()])?.is_some();
        Ok(is_here || !working(app, view, root, store)?.is_empty())
    })?;
    if busy {
        return Err(Error::Because(
            "An agent is working in this folder.".into(),
            json!({ "says": "files-busy", "reason": BUSY }),
        ));
    }
    Ok(())
}

/// Who changed a file in the turns that go.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum By {
    Turn,
    Git,
    Both,
}

impl By {
    pub fn of(brought: &Brought, name: &str) -> Self {
        match () {
            () if brought.mixed.contains(name) => Self::Both,
            () if brought.alone.contains(name) => Self::Git,
            () => Self::Turn,
        }
    }

    /// Of a file that changed again.
    pub fn and(self, other: Self) -> Self {
        if self == other { self } else { Self::Both }
    }
}

pub(super) async fn taken_back(repository: &Repository, noted: &[Checkpoint]) -> Result<Taken> {
    // By file: what it was before the first turn that changed it, and after the last.
    let mut files = BTreeMap::<String, (Option<Change>, By)>::new();
    let mut last = None::<&Snapshot>;
    for Checkpoint { store, before, after, brought, reason, .. } in noted {
        if let Some(reason) = reason {
            refuse!("{reason}");
        }
        let Some(after) = after else {
            refuse!({ "says": "files-unnoted" }, "Nobody noted the files the last turn ended with.")
        };
        if *store != repository.store {
            refuse!({ "says": "files-other-repository" }, "The folder became another repository during these turns.");
        }
        if let Some(last) = last {
            let between = changed(repository, last, before).await?;
            if let Some(name) = between.keys().filter(|name| files.contains_key(*name)).min() {
                return Err(conflict(name, "between these turns"));
            }
        }
        for (name, change) in changed(repository, before, after).await? {
            let by = By::of(brought, &name);
            match files.entry(name) {
                Entry::Vacant(new) => drop(new.insert((change, by))),
                Entry::Occupied(mut known) => {
                    let (before, was_by) = known.get_mut();
                    *before = before.take().zip(change).map(|(before, change)| Change { to: change.to, ..before });
                    *was_by = was_by.and(by);
                }
            }
        }
        last = Some(after);
    }
    files.retain(|_, (change, _)| change.as_ref().is_none_or(|change| change.from != change.to));

    let (mut back, mut git) = (vec![], GitFiles::default());
    for (name, (change, by)) in files {
        match (by, change) {
            (By::Git, _) => git.kept += 1,
            (By::Both, _) => {
                git.refused += 1;
                git.refused_paths.extend((git.refused <= NAMED).then_some(name));
            }
            (By::Turn, Some(change)) => back.push(Change { from: change.to, to: change.from, ..change }),
            (By::Turn, None) => {
                let sizes = noted.iter().flat_map(|noted| [Some(&noted.before), noted.after.as_ref()]).flatten();
                if sizes.filter_map(|snapshot| snapshot.large.get(&name)).any(|(size, _)| *size > LARGE) {
                    refuse!(
                        { "says": "files-large", "name": name, "max": LARGE >> 20 },
                        "{name} had a version over the {} MiB checkpoint limit, which has no copy.",
                        LARGE >> 20
                    );
                }
                refuse!(
                    { "says": "files-filtered", "name": name },
                    "{name} is converted by a filter of git, and has no copy."
                );
            }
        }
    }
    let git = (git.kept + git.refused > 0).then_some(git);
    match last {
        Some(last) if !back.is_empty() => Ok((Some(repository.make(&last.tree, &back).await?), git)),
        _ => Ok((None, git)),
    }
}

/// Puts back what a rewind changed, or the other way round, unless the files changed since.
pub async fn undo(app: &'static App, undo: &Undo) -> Result<Undo> {
    let repository = repository_of(app, &undo.root, &undo.store).await?;
    let _alone = app.repositories.lock(repository.store.clone()).await;
    refuse_busy(app, &repository)?;
    repository.undo(undo).await
}
