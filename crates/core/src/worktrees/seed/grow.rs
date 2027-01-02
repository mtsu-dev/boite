//! How a seed is made, kept near the commit that worktrees start from, and removed again. Nobody waits for any of it.

use super::{
    FACTS, FOLDER, Facts, OWN, PLAIN, READY, VERSION, are_filtered, discard, erase, index, name, setup, store,
    turns_into,
};
use crate::{
    App,
    error::{Result, log, refuse},
    git::Git,
    worktrees::{CHECKOUT, base, listed, make},
};
use api::{Time, projects::Project};
use host::{
    subvolume,
    task::{spawn, spawn_blocking},
};
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, Instant, SystemTime},
};
use tokio::time::sleep;

/// How long after a worktree was made: whoever it is for begins first. The tests do not wait as long.
static PACE: LazyLock<Duration> = LazyLock::new(|| {
    let set = env::var("BOITE_SEED_PACE").ok().and_then(|pace| pace.parse().ok());
    set.map_or(Duration::from_secs(20), Duration::from_millis)
});
/// A seed that no worktree was made of for this long goes.
const UNUSED: Duration = DAY.saturating_mul(14);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// What is on its way for longer than this was left there by a core that ended.
const LEFT: u64 = 60 * 60 * 1000;

/// Has the seed ready for the next worktree, now that `path` was made.
pub(in crate::worktrees) fn grow(app: &'static App, project: &str, path: &Path) {
    let seeds = &app.worktrees.seeds;
    let Some(root) = path.parent().filter(|_| cfg!(target_os = "linux")).map(Path::to_path_buf) else { return };
    if seeds.without.lock().contains(&root) || !seeds.waiting.lock().insert(root.clone()) {
        return;
    }
    let project = project.to_string();
    spawn(async move {
        sleep(*PACE).await;
        let _alone = seeds.growing.lock().await;
        seeds.waiting.lock().remove(&root);
        if let Err(error) = refresh(app, &project, &root).await {
            log!(Debug, "{project} has no new seed: {}", error.problem().message);
        }
    });
}

async fn refresh(app: &'static App, project: &str, root: &Path) -> Result<()> {
    // It may have gone while this waited.
    if !app.read(|view| view.rows::<Project>("", []))?.iter().any(|one| one.path == project) {
        return Ok(());
    }
    let git = Git::at(project).behind();
    let commit = base::known(&git, project, base::remote(&git).await?.as_deref()).await?.commit;
    let setup = setup(&git.clone().of_person(), project).await?;
    let seeds = root.join(FOLDER);
    sweep(&seeds);
    let ready = seeds.join(READY);
    let old_id = subvolume::id(&ready);
    // A project that was copied here has a plain folder there, which nothing can be made of.
    if old_id.is_err() && ready.symlink_metadata().is_ok_and(|found| found.is_dir()) {
        let ready = ready.clone();
        spawn_blocking(move || erase(&ready)).await?;
    }
    let old = Facts::of(&ready).ok().filter(|old| (old.version, &old.setup) == (VERSION, &setup));
    if old.as_ref().is_some_and(|old| old.commit == commit) {
        return Ok(());
    }
    fs::create_dir_all(&seeds)?;
    let next = name(&seeds, "next");
    if let Err(error) = subvolume::make(&next) {
        log!(Info, "worktrees in {} are made by git alone: {error}", root.display());
        app.worktrees.seeds.without.lock().insert(root.into());
        let _ = fs::remove_dir(&seeds);
        return Ok(());
    }
    let prepared = prepare(&git, &seeds, &next, old, Facts { version: VERSION, commit, setup }).await;
    spawn_blocking(move || {
        let grown = prepared.and_then(|()| take_place(&next, &ready));
        // Nothing comes of the old one either, now or later.
        if let (Err(_), Ok(id)) = (&grown, old_id) {
            discard(&seeds, &id);
        }
        erase(&next);
        grown
    })
    .await?
}

/// The new one in the place of the old, which has its name from then on.
fn take_place(next: &Path, ready: &Path) -> Result<()> {
    subvolume::flush(next)?;
    subvolume::freeze(next, true)?;
    if ready.symlink_metadata().is_ok() {
        subvolume::exchange(next, ready)?
    } else {
        fs::rename(next, ready)?
    }
    Ok(())
}

/// Puts the files of a commit in a new seed.
async fn prepare(git: &Git, seeds: &Path, next: &Path, old: Option<Facts>, facts: Facts) -> Result<()> {
    let own = next.join(OWN);
    let store = store(git).await?;
    let at = Git::at(next).with_store(store.clone()).with_index(own.join("index")).behind().within(CHECKOUT);
    // The new one has no index yet to find attributes in.
    let ready = seeds.join(READY);
    let there = at.clone().over(ready.clone()).with_index(ready.join(OWN).join("index"));
    let near = match old {
        Some(old) if turns_into(&there, &old, &facts.commit).await? => Some(old),
        _ => None,
    };
    if let Some(old) = near {
        // What both have is on the disk once.
        fs::remove_dir(next)?;
        subvolume::copy(&ready, next)?;
        pose(&own, &store, &facts.commit)?;
        at.run(PLAIN.iter().chain(&["read-tree", "-m", "-u", &old.commit, &facts.commit])).await?;
    } else {
        pose(&own, &store, &facts.commit)?;
        at.run(PLAIN.iter().chain(&["read-tree", &facts.commit])).await?;
        if are_filtered(&at, &at.run(["ls-files", "-z"]).await?).await? {
            refuse!("a filter writes some of its files");
        }
        at.run(PLAIN.iter().chain(&["checkout-index", "--all", "--index", "--quiet"])).await?;
    }
    let folder = next.to_path_buf();
    let index = spawn_blocking(move || index::date(&folder, &folder.join(OWN).join("index"))).await??;
    fs::write(own.join("index"), index)?;
    Ok(fs::write(own.join(FACTS), serde_json::to_vec(&facts)?)?)
}

/// Has git take a seed for a repository of its own, at its commit: `git clean -fdx` in the project leaves those alone,
/// and would say of each file here that it cannot be removed. With a commit that is there, `git add` passes it as well.
fn pose(own: &Path, store: &Path, commit: &str) -> Result<()> {
    fs::create_dir_all(own.join("refs"))?;
    fs::create_dir_all(own.join("objects/info"))?;
    fs::write(own.join("objects/info/alternates"), format!("{}\n", store.join("objects").display()))?;
    Ok(fs::write(own.join("HEAD"), format!("{commit}\n"))?)
}

/// Removes what a core that ended had on its way.
fn sweep(seeds: &Path) {
    for entry in fs::read_dir(seeds).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let since = name.to_str().and_then(|name| name.strip_prefix("new-").or(name.strip_prefix("next-")));
        let since = since.and_then(|since| since.split_once('-')?.0.parse::<u64>().ok());
        if since.is_some_and(|since| since + LEFT < Time::now().0 as u64) {
            erase(&entry.path());
        }
    }
}

/// Removes the seed of a folder of worktrees.
pub(in crate::worktrees) fn fell(root: &Path) {
    let seeds = root.join(FOLDER);
    // A link is not ours.
    if seeds.symlink_metadata().is_ok_and(|found| found.is_dir()) {
        sweep(&seeds);
        erase(&seeds.join(READY));
        let _ = fs::remove_dir(&seeds);
    }
}

/// A project goes, and the seed in each of these folders with it.
pub(in crate::worktrees) fn forget(app: &'static App, roots: [PathBuf; 2]) {
    spawn(async move {
        let _alone = app.worktrees.seeds.growing.lock().await;
        spawn_blocking(move || roots.iter().for_each(|root| fell(root))).await
    });
}

/// Removes the seeds that nobody used for long. Once a day is enough for that, and git is asked about every project.
pub(in crate::worktrees) async fn tidy(app: &'static App) -> Result<()> {
    let seeds = &app.worktrees.seeds;
    if !cfg!(target_os = "linux") || seeds.tidied.lock().is_some_and(|last| last.elapsed() < DAY) {
        return Ok(());
    }
    *seeds.tidied.lock() = Some(Instant::now());
    let _alone = seeds.growing.lock().await;
    let (projects, mut roots) = app.read(|view| {
        let projects = view.rows::<Project>("", [])?;
        let roots = projects.iter().map(|project| make::root(view, project)).collect::<Result<HashSet<_>>>()?;
        Ok((projects, roots))
    })?;
    for project in &projects {
        roots.insert(make::own_root(project));
        if listed::has_git(project).await {
            let all = listed::read(&project.path).await.unwrap_or_default();
            roots.extend(all.iter().filter_map(|one| Some(Path::new(&one.path).parent()?.to_path_buf())));
        }
    }
    let over = SystemTime::now() - UNUSED;
    spawn_blocking(move || {
        for root in roots {
            // Each worktree that is made of it leaves its mark there.
            let last = fs::metadata(root.join(FOLDER)).and_then(|seeds| seeds.modified());
            if last.is_ok_and(|last| last < over) {
                fell(&root);
            }
        }
    })
    .await?;
    Ok(())
}
