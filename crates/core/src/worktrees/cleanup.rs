//! The worktrees whose conversations are over go on their own, and only when nothing would be lost.
//!
//! One goes an hour after the last conversation in it was put away, if nothing in it is uncommitted. What git ignores
//! is made again by the tools that made it, and goes too unless the settings say otherwise. Its branch goes with it
//! when another branch has its commit, or a pull request was merged with exactly that; else the branch stays, and the
//! next message checks it out again. So it goes for a conversation that nobody touched for a long time.

use super::{
    emptied::Leftovers,
    listed::{self, Holder, Listed},
    make,
    removal::{self, Branch, Settled},
    seed,
    waits::{Claims, Unless, is_claimed, linked, waits},
};
use crate::{
    App,
    error::{Error, Result, log},
    git::Git,
    pulls::{self, Head},
    settings::settings,
    store::Tx,
    threads,
    timers::{self, Timer},
    turns,
};
use api::{
    ProjectId, ThreadId, Time,
    projects::Project,
    settings::{KeepWhen, StorageCleanup},
    threads::Thread,
    worktrees::{Action, Item, ItemKind, MergedIn, RemovedBecause, WorktreeRemoved},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// When the core looks: after its start, from then on, and once a subagent is done.
const FIRST: Duration = Duration::from_secs(5 * 60);
const EVERY: Duration = Duration::from_secs(10 * 60);
const SOON: Duration = Duration::from_secs(30);
/// What one look does at most: a hundred worktrees go in an hour, not in one burst of git.
const REMOVALS: usize = 8;
const PROOFS: usize = 8;
const ROOM: Duration = Duration::from_secs(120);
/// One that stays for what is in it is not looked at again before this, unless its commit changed.
const AGAIN: Duration = Duration::from_secs(60 * 60);

/// Why one stayed the last time.
pub(super) struct Kept {
    project: ProjectId,
    why: String,
    until: Option<(Option<String>, Time)>,
}

pub(super) fn start(tx: &mut Tx) -> Result<()> {
    timers::set(tx, &Timer::Cleanup, tx.now + FIRST)
}

/// A subagent is done: nobody goes back to its folder.
pub fn hasten(tx: &mut Tx) -> Result<()> {
    timers::hasten(tx, &Timer::Cleanup, tx.now + SOON)
}

pub fn due(tx: &mut Tx) -> Result<()> {
    tx.then(|app| {
        host::task::spawn(async move {
            // Somebody who has it look at everything does more than this would.
            if let Ok(_one) = app.worktrees.pass.try_lock()
                && let Err(error) = pass(app, true, true).await
            {
                log!("the cleanup of worktrees failed: {error:?}");
            }
            if let Err(error) = seed::tidy(app).await {
                log!("the seeds of worktrees stay: {error:?}");
            }
        });
    });
    timers::set(tx, &Timer::Cleanup, tx.now + EVERY)
}

/// Every worktree the rules are for, and what they do to it: at once when it is to `apply`.
pub(super) async fn all(app: &'static App, apply: bool) -> Result<Vec<Item>> {
    let _one = app.worktrees.pass.lock().await;
    pass(app, apply, false).await
}

struct Pass {
    app: &'static App,
    apply: bool,
    /// Whether it does only so much.
    bounded: bool,
    began: Instant,
    removals: usize,
    proofs: usize,
    rules: StorageCleanup,
    holders: Vec<Holder>,
    heads: Vec<Head>,
    items: Vec<Item>,
}

async fn pass(app: &'static App, apply: bool, bounded: bool) -> Result<Vec<Item>> {
    let (projects, rules, heads, has_lost) = app.read(|view| {
        let rules = settings(view)?.storage_cleanup;
        Ok((view.rows::<Project>("", [])?, rules, pulls::open_heads(view)?, view.has_lost()))
    })?;
    // The rules may not be those that the person chose. Whoever asks for it sees what goes.
    if bounded && has_lost {
        return Ok(vec![]);
    }
    let holders = listed::holders(app).await?;
    let (began, items) = (Instant::now(), vec![]);
    let (removals, proofs) = if bounded { (REMOVALS, PROOFS) } else { (usize::MAX, usize::MAX) };
    let mut pass = Pass { app, apply, bounded, began, removals, proofs, rules, holders, heads, items };
    for project in projects.iter().filter(|project| project.auto_remove_worktrees != Some(false)) {
        if pass.is_over() {
            break;
        }
        if let Err(error) = pass.project(project).await {
            // A folder that is gone, or a git that fails there, says nothing of the others.
            log!(Info, "the cleanup of worktrees skipped {}: {}", project.name, error.problem().message);
        }
    }
    Ok(pass.items)
}

impl Pass {
    fn is_over(&self) -> bool {
        self.bounded && (self.removals == 0 || self.began.elapsed() >= ROOM)
    }

    async fn project(&mut self, project: &Project) -> Result<()> {
        let app = self.app;
        let shared = app.read(|view| make::root(view, project))?;
        let roots = [make::own_root(project), shared];
        // No git for a project that has none.
        if !roots.iter().any(|root| root.exists()) || !listed::has_git(project).await {
            return Ok(());
        }
        let (roots, own) = (roots.map(listed::key), listed::key(&project.path));
        let mut all = listed::listed(app, project).await?;
        if self.apply && all.iter().any(|one| removal::is_aside(&one.path)) {
            let _alone = super::gate(app, &project.path).await;
            if removal::resume(app, project, &all).await? {
                all = listed::read(&project.path).await?;
            }
        }
        let claims = Claims::of(project);
        let mut seen = HashSet::new();
        for one in all.iter().filter(|one| !one.is_main && one.key != own && !removal::is_aside(&one.path)) {
            if self.is_over() {
                return Ok(());
            }
            if !roots.iter().any(|root| one.key != *root && one.key.starts_with(root)) {
                continue;
            }
            seen.insert(one.key.clone());
            self.weigh(project, one, &claims).await;
        }
        app.worktrees.kept.lock().retain(|key, kept| kept.project != project.id || seen.contains(key));
        Ok(())
    }

    /// Finds out what becomes of a worktree, does it, and remembers why one stays.
    async fn weigh(&mut self, project: &Project, one: &Listed, claims: &Claims<'_>) {
        let item = |action, reason: String| Item {
            kind: ItemKind::Worktree,
            path: one.path.clone(),
            project_id: Some(project.id),
            branch: one.branch.clone(),
            action,
            reason,
            done: None,
            error: None,
        };
        // A prune would also drop what git knows of one on a disk that is only away.
        if !Path::new(&one.path).exists() {
            let why = "its folder is gone; its registration stays for `git worktree prune`";
            self.items.push(item(Action::Keep, self.keep(project, one, why.into(), false)));
            return;
        }
        let known = |kept: &Kept| kept.until.as_ref().is_some_and(|(head, at)| *head == one.head && *at > Time::now());
        if self.bounded && self.app.worktrees.kept.lock().get(&one.key).is_some_and(known) {
            return;
        }
        let days = i64::from(self.rules.worktree_idle_days.0);
        let giving = match waits(self.app, one, &self.within(one), &self.heads, claims, days).await {
            Ok(giving) => giving,
            Err(why) => {
                self.items.push(item(Action::Keep, self.keep(project, one, why, false)));
                return;
            }
        };
        match self.settle(project, one, claims, &giving).await {
            Err(why) => self.items.push(item(Action::Keep, self.keep(project, one, why, true))),
            // The next look has more time for it.
            Ok(None) => {}
            Ok(Some((action, why))) => {
                if self.apply {
                    self.app.worktrees.kept.lock().remove(&one.key);
                    self.removals = self.removals.saturating_sub(1);
                }
                self.items.push(Item { done: self.apply.then_some(true), ..item(action, why) });
            }
        }
    }

    /// Says in the log why one stays when that is news, and gives it back.
    fn keep(&self, project: &Project, one: &Listed, why: String, waits: bool) -> String {
        let until = waits.then(|| (one.head.clone(), Time::now() + AGAIN));
        let kept = Kept { project: project.id, why: why.clone(), until };
        let before = self.app.worktrees.kept.lock().insert(one.key.clone(), kept);
        if before.is_none_or(|before| before.why != why) {
            log!(Info, "kept the worktree {}: {why}", one.path);
        }
        why
    }

    fn within(&self, one: &Listed) -> Vec<&Holder> {
        self.holders.iter().filter(|holder| holder.folder.starts_with(&one.key)).collect()
    }

    /// Removes it, or says what would be done, if it would lose nothing. `None` when it is left for the next time.
    async fn settle(
        &mut self,
        project: &Project,
        one: &Listed,
        claims: &Claims<'_>,
        giving: &[ThreadId],
    ) -> Unless<Option<(Action, String)>> {
        let Some(branch) = &one.branch else {
            return Err("a detached head: only a worktree on a branch is removed on its own".into());
        };
        let Some(head) = &one.head else { return Err("git names no commit for it".into()) };
        if let Some(why) = &one.locked {
            let why = if why.is_empty() { String::new() } else { format!(" ({why})") };
            return Err(format!("git keeps it locked{why}"));
        }
        let folder = host::identity(Path::new(&one.path)).map_err(|_| "its folder cannot be read")?;
        let ignored = self.rules.worktree_keep_when == KeepWhen::UncommittedChanges;
        unsaved(one, ignored).await?;
        let unmerged = giving.is_empty() && listed::is_unmerged(&Git::at(&project.path), one).await.map_err(unread)?;
        let mut merged = None;
        if unmerged && self.apply {
            let Some(left) = self.proofs.checked_sub(1) else { return Ok(None) };
            self.proofs = left;
            let here = self.within(one);
            let owner = here.iter().find(|holder| !holder.is_deleted).map(|holder| holder.id);
            merged = pulls::merged(self.app, owner, project, Some(branch), head).await;
        }
        let stays = !giving.is_empty() || unmerged && merged.is_none();
        let action = if stays { Action::Retire } else { Action::Remove };
        let why = if !giving.is_empty() {
            let were = if giving.len() == 1 { " was" } else { "s were" };
            let days = self.rules.worktree_idle_days.0;
            format!(
                "its conversation{were} idle for {days} days; {branch} stays and the next message checks it out again"
            )
        } else if let Some(merged) = &merged {
            format!("pull request #{} merged", merged.number)
        } else if stays {
            let if_asked = if self.apply { "" } else { " (and goes too if a merged pull request names its head)" };
            format!("put away with commits on no other branch; {branch} keeps them{if_asked}")
        } else {
            "put away, nothing left that another branch lacks".into()
        };
        if !self.apply {
            return Ok(Some((action, why)));
        }
        let remotes = claims.remotes().await;
        let rule = if stays {
            Branch::Stays
        } else if merged.is_some() {
            Branch::Proved
        } else {
            Branch::Contained
        };
        let settled = Settled { project, one, folder, giving, branch: rule, ignored };
        let late = || {
            let heads = self.app.read(|view| pulls::open_heads(view))?;
            if is_claimed(&heads, branch, remotes) { Err(Error::Refused(linked(branch))) } else { Ok(()) }
        };
        let gone = removal::remove(self.app, &settled, late).await;
        let branch_deleted = gone.map_err(|error| {
            if matches!(error, Error::Internal(_)) {
                log!("the removal of {} failed: {error:?}", one.path);
            }
            format!("the removal refused: {}", error.problem().message)
        })?;
        log!(
            Info,
            "{} the worktree {} ({why}), branch {branch} {}",
            if stays { "retired" } else { "removed" },
            one.path,
            if branch_deleted { "deleted" } else { "kept" }
        );
        // One that comes back by itself needs no word about it.
        if !stays {
            let threads: Vec<_> = self.within(one).iter().map(|holder| holder.id).collect();
            tell(self.app, &threads, one, branch_deleted, merged).map_err(unread)?;
        }
        Ok(Some((action, why)))
    }
}

/// Refuses one with files that no commit has.
async fn unsaved(one: &Listed, ignored: bool) -> Unless<()> {
    let left = Leftovers::of(&Git::at(&one.path)).await.map_err(unread)?;
    let some = |files: &[PathBuf], what: &str| {
        let names = files.iter().take(3).map(|file| file.display().to_string()).collect::<Vec<_>>().join(", ");
        (!files.is_empty()).then(|| format!("{} {what} ({names})", files.len()))
    };
    let changed = left.changed.len();
    let changed = (changed > 0).then(|| format!("{changed} uncommitted change{}", if changed == 1 { "" } else { "s" }));
    let ignored = if ignored { None } else { some(&left.ignored, "ignored") };
    let why: Vec<_> = [changed, some(&left.untracked, "untracked"), ignored].into_iter().flatten().collect();
    if why.is_empty() { Ok(()) } else { Err(why.join("; ")) }
}

/// Writes in the rows of conversations that their worktree is gone, also in those that can still be brought back.
pub(super) fn tell(
    app: &'static App,
    ids: &[ThreadId],
    one: &Listed,
    branch_deleted: bool,
    pull_request: Option<MergedIn>,
) -> Result<()> {
    let reason = if pull_request.is_some() { RemovedBecause::PrMerged } else { RemovedBecause::Clean };
    app.write(|tx| {
        let removed_at = tx.now;
        let removed = |path: &str| WorktreeRemoved {
            path: path.into(),
            branch: one.branch.clone(),
            branch_deleted,
            reason,
            pull_request: pull_request.clone(),
            removed_at,
        };
        for id in ids {
            if tx.find::<Thread>(*id)?.is_some() {
                // An agent that is kept ready there has lost its folder.
                turns::review(tx, *id);
                threads::edit(tx, *id, |thread| thread.worktree_removed = Some(removed(&thread.cwd)))?;
            } else {
                let sql = "UPDATE trash SET data = json_set(data, '$.worktreeRemoved', json(?2)) WHERE id = ?1";
                tx.execute(sql, (id, serde_json::to_string(&removed(&one.path))?))?;
            }
        }
        Ok(())
    })
}

fn unread(error: impl Into<Error>) -> String {
    format!("git could not check it: {}", error.into().problem().message)
}
