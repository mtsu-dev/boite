//! Folders where agents put what they need for one task, which a person named in the settings.
//!
//! Each folder in one of them goes after some days without a change, unless its name is kept or something in it can
//! still be work: a repository with what is nowhere else, a project, a conversation, a program that works there.

use super::{
    emptied::{hidden_change, is_repository, staged},
    listed::key,
};
use crate::{
    App, disk,
    error::{Result, log},
    git::Git,
    settings::settings,
    store::Tx,
    timers::{self, Timer},
    token,
};
use api::{
    projects::Project,
    worktrees::{Action, Item, ItemKind},
};
use host::task::spawn_blocking;
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// When the core looks: after its start, and from then on.
const FIRST: Duration = Duration::from_secs(10 * 60);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const DAY: u64 = 24 * 60 * 60;
/// What a folder is called while it goes: one that is half gone is nobody's work.
const TRASH: &str = ".boite-trash-";
/// More files than this cannot be looked through, nor more repositories.
const SEARCHED: usize = 200_000;
const REPOSITORIES: usize = 50;
/// Tools make these again. What is in them says nothing of when somebody worked.
const REBUILT: [&str; 12] = [
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    ".gradle",
    ".next",
    ".svelte-kit",
    ".turbo",
    ".cache",
    "target",
    "DerivedDataCache",
    "Intermediate",
];

pub(super) fn start(tx: &mut Tx) -> Result<()> {
    timers::set(tx, &Timer::Scratch, tx.now + FIRST)
}

pub fn due(tx: &mut Tx) -> Result<()> {
    tx.then(|app| {
        host::task::spawn(async move {
            if let Err(error) = all(app, true).await {
                log!("the cleanup of scratch folders failed: {error:?}");
            }
        });
    });
    timers::set(tx, &Timer::Scratch, tx.now + EVERY)
}

/// Every folder in those that a person named, and what becomes of it: at once when it is to `apply`.
pub(super) async fn all(app: &'static App, apply: bool) -> Result<Vec<Item>> {
    let _one = app.worktrees.scratch.lock().await;
    let rules = app.read(|view| settings(view))?.storage_cleanup;
    let mut items = vec![];
    for folder in rules.scratch_folders.0.iter().map(|folder| Path::new(&folder.0)) {
        let days = u64::from(rules.scratch_after_days.0);
        let is_kept = |name: &str| rules.scratch_keep.0.iter().any(|kept| kept.0 == name);
        match within(app, folder, days, is_kept, apply).await {
            Ok(found) => items.extend(found),
            Err(error) => {
                log!(Info, "the cleanup of scratch folders skipped {}: {}", folder.display(), error.problem().message);
            }
        }
    }
    Ok(items)
}

async fn within(
    app: &'static App,
    folder: &Path,
    days: u64,
    is_kept: impl Fn(&str) -> bool,
    apply: bool,
) -> Result<Vec<Item>> {
    let Ok(real) = host::real(folder) else { return Ok(vec![]) };
    let is_home = || env::home_dir().is_some_and(|home| key(&home) == key(&real));
    if real.parent().is_none() || is_home() || real.join(".git").exists() {
        let why = "a disk, the home folder or a git checkout is not a scratch folder";
        log!("the cleanup of scratch folders skipped {}: {why}", folder.display());
        return Ok(vec![]);
    }
    let entries = fs::read_dir(&real)?.flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    let mut names: Vec<_> = entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut items = vec![];
    let busy = working();
    for name in names {
        let path = real.join(&name);
        if apply && name.starts_with(TRASH) {
            // Another core was in the middle of it.
            let _ = spawn_blocking(move || fs::remove_dir_all(path)).await?;
            continue;
        }
        if name.starts_with('.') {
            continue;
        }
        let mut linked = BTreeSet::new();
        let why = if is_kept(&name) {
            Some("kept by name (storageCleanup.scratchKeep)".into())
        } else {
            let why = keeps(app, &path, days, &busy, &mut linked).await;
            why.unwrap_or_else(|error| Some(format!("it could not be checked: {}", error.problem().message)))
        };
        items.push(match why {
            Some(why) => item(&path, Action::Keep, why),
            None => remove(app, &path, days, &linked, apply).await?,
        });
    }
    Ok(items)
}

fn item(path: &Path, action: Action, reason: String) -> Item {
    let path = path.to_string_lossy().into();
    Item { kind: ItemKind::Scratch, path, project_id: None, branch: None, action, reason, done: None, error: None }
}

/// Why it stays, if it does. The repositories its worktrees belong to are `linked`.
async fn keeps(
    app: &'static App,
    path: &Path,
    days: u64,
    working: &[PathBuf],
    linked: &mut BTreeSet<PathBuf>,
) -> Result<Option<String>> {
    if let Some(why) = busy(app, path, working)? {
        return Ok(Some(why));
    }
    let searched = path.to_path_buf();
    let Some(found) = spawn_blocking(move || search(&searched)).await?? else {
        return Ok(Some(format!(
            "over {SEARCHED} files: too many to date it and check it for git work; delete it by hand or keep it by name"
        )));
    };
    let age = SystemTime::now().duration_since(found.newest).unwrap_or_default().as_secs() / DAY;
    if age < days {
        let s = if age == 1 { "" } else { "s" };
        return Ok(Some(format!("changed {age} day{s} ago, kept for {days}")));
    }
    if found.repositories.len() > REPOSITORIES {
        return Ok(Some(format!("{} git repositories: too many to check", found.repositories.len())));
    }
    for repository in &found.repositories {
        if is_committed(&found.repositories, repository).await? {
            continue;
        }
        if let Err(why) = is_elsewhere(path, repository, linked).await {
            return Ok(Some(why));
        }
    }
    Ok(None)
}

/// Who is at work in it: a project, a conversation that was not put away, or a program.
fn busy(app: &'static App, path: &Path, working: &[PathBuf]) -> Result<Option<String>> {
    let own = key(path);
    let holds = |folder: &str| key(Path::new(folder)).starts_with(&own);
    let (projects, threads) = app.read(|view| {
        let threads = "SELECT data ->> 'cwd', data ->> 'title', id FROM threads WHERE NOT archived";
        let threads = view.all(threads, [], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, api::ThreadId>(2)?))
        })?;
        Ok((view.rows::<Project>("", [])?, threads))
    })?;
    if let Some(project) = projects.iter().find(|project| holds(&project.path)) {
        return Ok(Some(format!("the Boite project {} is inside it", project.name)));
    }
    if let Some((_, title, id)) = threads.iter().find(|(cwd, ..)| holds(cwd)) {
        return Ok(Some(format!("the conversation \"{title}\" ({id}) works in it")));
    }
    let working = working.iter().find(|folder| folder.starts_with(&own));
    Ok(working.map(|folder| format!("a process works in {}", folder.display())))
}

/// The folders that programs work in, where the system tells.
fn working() -> Vec<PathBuf> {
    let programs = fs::read_dir("/proc").into_iter().flatten().flatten();
    let folders = programs.filter_map(|program| fs::read_link(program.path().join("cwd")).ok());
    folders.map(|folder| disk::key(folder.to_string_lossy().trim_end_matches(" (deleted)")).into()).collect()
}

struct Found {
    newest: SystemTime,
    repositories: Vec<PathBuf>,
}

/// When something in it changed last, and the repositories in it. `None` when there is too much of it.
fn search(root: &Path) -> Result<Option<Found>> {
    let mut found = Found { newest: fs::symlink_metadata(root)?.modified()?, repositories: vec![] };
    let (mut folders, mut left) = (vec![root.to_path_buf()], SEARCHED);
    while let Some(folder) = folders.pop() {
        // One that nobody may read, or that went meanwhile, says nothing.
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        if is_repository(&folder, true) {
            found.repositories.push(folder.clone());
        }
        for entry in entries {
            let entry = entry?;
            let Some(less) = left.checked_sub(1) else { return Ok(None) };
            left = less;
            // Whoever reads a repository changes this folder.
            if entry.file_name() == ".git" {
                continue;
            }
            let Ok(about) = entry.metadata() else { continue };
            found.newest = found.newest.max(about.modified()?);
            if about.is_dir() && !REBUILT.iter().any(|name| entry.file_name() == *name) {
                folders.push(entry.path());
            }
        }
    }
    Ok(Some(found))
}

/// Whether the files of a repository without files of its own are files of the one around it, for a test of that one:
/// what is said of the one around is said of both.
async fn is_committed(all: &[PathBuf], repository: &Path) -> Result<bool> {
    let around = all.iter().filter(|around| repository.starts_with(around) && around.as_path() != repository);
    let Some(around) = around.max_by_key(|around| around.as_os_str().len()) else { return Ok(false) };
    if is_repository(repository, false) {
        return Ok(false);
    }
    Ok(staged(&Git::at(around), around).await?.tracks_bare(repository.strip_prefix(around)?))
}

/// Says what a repository has that is nowhere else.
async fn is_elsewhere(
    root: &Path,
    repository: &Path,
    linked: &mut BTreeSet<PathBuf>,
) -> std::result::Result<(), String> {
    let place = repository.strip_prefix(root).ok().filter(|place| !place.as_os_str().is_empty());
    let place = place.unwrap_or(Path::new(".")).display();
    // One without files of its own. Told where it is, git does not take the one around it instead.
    let is_bare = !is_repository(repository, false);
    let git = Git::at(repository);
    let git = if is_bare { git.with_store(repository.into()) } else { git };
    let run = async |args: &[&str], failed: String| match git.finish(args, &[]).await {
        Ok(output) if output.status.success() => Ok(String::from_utf8_lossy(&output.stdout).trim().to_string()),
        Ok(output) => {
            let said = String::from_utf8_lossy(&output.stderr).trim().lines().next().map(str::to_string);
            let said = said.unwrap_or_else(|| format!("exit {}", output.status.code().unwrap_or(-1)));
            Err(format!("{failed}: {said}"))
        }
        Err(error) => Err(format!("{failed}: {}", error.problem().message)),
    };
    let none = |found: String, why: String| if found.is_empty() { Ok(()) } else { Err(why) };
    if !is_bare {
        let status = ["status", "--porcelain=v1", "--untracked-files=normal"];
        let unread = format!("git could not read the repository at {place}");
        none(run(&status, unread.clone()).await?, format!("uncommitted changes in {place}"))?;
        let hidden = async { hidden_change(&git, repository, &staged(&git, repository).await?.hidden).await }.await;
        let hidden = hidden.map_err(|error| format!("{unread}: {}", error.problem().message))?.unwrap_or_default();
        none(hidden.clone(), format!("changes in {place} that git was told not to look at ({hidden})"))?;
    }
    if repository.join(".git").is_file() {
        // The branch of a worktree stays in its repository.
        let lonely = ["rev-list", "--max-count=1", "HEAD", "--not", "--branches", "--tags", "--remotes"];
        let lonely = run(&lonely, format!("git could not read the head of the worktree at {place}")).await?;
        none(lonely, format!("a detached head in {place} with commits no branch has"))?;
        let common = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        let failed = format!("git could not find the repository the worktree at {place} belongs to");
        let common = PathBuf::from(run(&common, failed).await?);
        if !key(&common).starts_with(key(root)) {
            linked.insert(common);
        }
        return Ok(());
    }
    let lonely = ["rev-list", "--max-count=1", "--all", "--not", "--remotes"];
    let lonely = run(&lonely, format!("git could not compare {place} with its remotes")).await?;
    none(lonely, format!("commits not pushed in {place}"))?;
    let failed = format!("git could not list the worktrees of {place}");
    let worktrees = run(&["worktree", "list", "--porcelain"], failed).await?;
    let mut worktrees = worktrees.lines().filter_map(|line| line.strip_prefix("worktree "));
    let outside = worktrees.find(|path| !key(Path::new(path)).starts_with(key(root)));
    none(
        outside.unwrap_or_default().into(),
        format!("the repository at {place} has a worktree outside it ({})", outside.unwrap_or_default()),
    )
}

/// Moves it out of the way after a last look at who works in it, and deletes it.
async fn remove(app: &'static App, path: &Path, days: u64, linked: &BTreeSet<PathBuf>, apply: bool) -> Result<Item> {
    let reason = format!("untouched for {days} days or more, no git work and nothing running in it");
    if !apply {
        return Ok(item(path, Action::Remove, reason));
    }
    if let Some(why) = busy(app, path, &working())? {
        return Ok(item(path, Action::Keep, why));
    }
    let trash = path.with_file_name(format!("{TRASH}{}", token::id::<8>("")));
    let (from, to) = (path.to_path_buf(), trash.clone());
    let gone = spawn_blocking(move || fs::rename(from, &to).and_then(|()| fs::remove_dir_all(&to))).await?;
    let removed = item(path, Action::Remove, reason);
    if let Err(error) = gone {
        log!("the scratch folder {} (now {}) could not be deleted: {error}", path.display(), trash.display());
        return Ok(Item { done: Some(false), error: Some(error.to_string()), ..removed });
    }
    for repository in linked {
        // Its branch can be checked out elsewhere again.
        let _ = Git::at(repository).ask(["worktree", "prune"]).await;
    }
    log!(Info, "deleted the scratch folder {}: {}", path.display(), removed.reason);
    Ok(Item { done: Some(true), ..removed })
}
