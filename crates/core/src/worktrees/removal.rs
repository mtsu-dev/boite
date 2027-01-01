//! A worktree that goes on its own. Nothing in it is lost, whoever writes in it meanwhile.
//!
//! It is moved aside first, so nobody finds it by its name any more, and looked at again there. What is written after
//! that look is kept, and [`recoveries`](super::recoveries) names it. A core that ends in the middle leaves a folder
//! that says by its name what it was, and the next one [goes on](resume).

use super::{
    CHECKOUT, KEPT,
    base::commit,
    emptied::{Leftovers, clear},
    gate, key,
    listed::{self, Listed},
    seed,
    undo::unlock,
    vacant,
};
use crate::{
    App, checkpoints,
    error::{Error, Result, log, refuse},
    git::Git,
};
use api::{ThreadId, Time, projects::Project, threads::Thread, worktrees::Recovery};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use tokio::time::sleep;

/// What a folder that is being removed is called, before its own name.
const ASIDE: &str = ".boite-removing-";
/// The files that somebody wrote too late, and what says where they were.
pub(super) const SAVED: &str = "saved";
const SAYS: &str = "recovery.json";
/// How long what an agent held may take to be free. Windows moves no folder that a program runs in, and the turn of an
/// agent is over a moment before the agent is gone.
const LET_GO: Duration = Duration::from_secs(2);
/// More commits than this in the log of one worktree are not looked at one by one.
const LOGGED: usize = 2_000;

/// A worktree that was found to have nothing to lose.
pub(super) struct Settled<'a> {
    pub project: &'a Project,
    pub one: &'a Listed,
    /// The folder that was looked at, whatever is in its place by now.
    pub folder: [u64; 2],
    /// Conversations that are not put away, and give it up all the same.
    pub giving: &'a [ThreadId],
    pub branch: Branch,
    /// Whether what git ignores goes too.
    pub ignored: bool,
}

/// What becomes of its branch.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Branch {
    Stays,
    /// It goes if another branch has its commit.
    Contained,
    /// It goes if it still is where it was.
    Proved,
}

pub(super) fn is_aside(path: &str) -> bool {
    let above = Path::new(path).parent().and_then(Path::file_name);
    above.is_some_and(|name| name.to_string_lossy().starts_with(ASIDE))
}

/// Removes it, unless anything is not as it was when it was looked at. Says whether its branch went too.
pub(super) async fn remove(app: &'static App, it: &Settled<'_>, late: impl Fn() -> Result<()>) -> Result<bool> {
    let (project, one) = (it.project, it.one);
    let (Some(branch), Some(head)) = (&one.branch, &one.head) else {
        refuse!("{} has a detached head: only a worktree on a branch is removed on its own", one.path);
    };
    let _alone = gate(app, &project.path).await;
    let now = listed::read(&project.path).await?;
    if now.iter().find(|now| now.path == one.path) != Some(one) {
        refuse!("{} is no longer the worktree the cleanup checked: git lists something else there", one.path);
    }
    if host::identity(Path::new(&one.path)).ok() != Some(it.folder) {
        refuse!("{} is no longer the worktree the cleanup checked: another folder is at its path", one.path);
    }
    // Before anybody is asked: a turn that begins from here on waits, and one that began is seen.
    let _leaving = Leaving::new(app, &one.key);
    vacant(app, project, one, it.giving).await?;
    checkpoints::settle(app, Path::new(&one.path)).await?;
    late()?;
    let git = Git::at(&project.path).of_person().within(CHECKOUT);
    let (own, aside) = aside(&one.path)?;
    // An empty one is of a core that ended before git moved anything.
    let _ = fs::remove_dir(&own);
    fs::create_dir(&own).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => {
            Error::Refused(format!("an interrupted removal of {} still needs recovery", one.path))
        }
        _ => error.into(),
    })?;
    let began = Instant::now();
    while let Err(error) = git.run(["worktree", "move", &one.path, &aside]).await {
        if !cfg!(windows) || began.elapsed() >= LET_GO {
            let _ = fs::remove_dir(&own);
            return Err(error);
        }
        sleep(Duration::from_millis(200)).await;
    }
    let cleared = async {
        // Whoever began in it a moment ago is known by now, and its folder comes back.
        vacant(app, project, one, it.giving).await?;
        let at = Git::at(&aside);
        let is_on =
            at.ask(["symbolic-ref", "--quiet", "HEAD"]).await?.is_some_and(|on| on == format!("refs/heads/{branch}"));
        if !is_on || at.line(["rev-parse", "--verify", "HEAD"]).await? != *head {
            refuse!("{} left {branch} at the commit its removal proved", one.path);
        }
        keep_lonely(&at, &one.path).await?;
        clear(&at, &one.path, &aside, it.ignored, false).await
    };
    if let Err(error) = cleared.await {
        // It may have begun to empty it. What is there stays as it is.
        let _ = Git::at(&aside).ask(["checkout-index", "--all", "--quiet"]).await;
        git.run(["worktree", "move", &aside, &one.path]).await?;
        tell_saved(&one.path, Some(head), &own)?;
        return Err(error);
    }
    finish(&git, &one.path, Some(head), &own, &aside).await?;
    Ok(it.branch != Branch::Stays && late().is_ok() && forget(&git, project, branch, head, it.branch).await?)
}

/// While a folder is in it, no git looks into the folder.
pub(super) struct Leaving(&'static App, PathBuf);

impl Leaving {
    pub fn new(app: &'static App, key: &Path) -> Self {
        app.worktrees.leaving.lock().insert(key.into());
        Self(app, key.into())
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.worktrees.leaving.lock().remove(&self.1);
    }
}

/// The folder a worktree is moved into, and where it is then.
fn aside(path: &str) -> Result<(PathBuf, String)> {
    let path = Path::new(path);
    let (Some(above), Some(name)) = (path.parent(), path.file_name()) else {
        refuse!({ "says": "worktree-not", "folder": path.display().to_string() }, "{} is no worktree.", path.display());
    };
    let own = above.join(format!("{ASIDE}{}", name.to_string_lossy()));
    let aside = own.join("checkout").to_string_lossy().into_owned();
    Ok((own, aside))
}

/// Gives the commits that only the log of a worktree knows a name in the repository: the log goes with it.
async fn keep_lonely(git: &Git, path: &str) -> Result<()> {
    let log = ["log", "--walk-reflogs", "--no-show-signature", "--format=%H", "HEAD", "--"];
    let log = git.ask(log).await?.unwrap_or_default();
    let own = git.line(["for-each-ref", "--format=%(objectname)", "refs/worktree/", "refs/bisect/"]).await?;
    let known: BTreeSet<_> = log.lines().chain(own.lines()).filter(|commit| !commit.is_empty()).collect();
    if known.len() > LOGGED {
        refuse!("its HEAD log names {} commits: too many to check one by one", known.len());
    }
    if known.is_empty() {
        return Ok(());
    }
    let others = ["--not", "--branches", "--tags", "--remotes"];
    let args = ["rev-list", "--ignore-missing"].into_iter().chain(known.iter().copied()).chain(others);
    let lonely = git.line(args).await?;
    let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy();
    let name = name.replace(|letter: char| !letter.is_ascii_alphanumeric() && !"-_".contains(letter), "-");
    for commit in lonely.lines().filter(|commit| known.contains(commit)) {
        git.run(["update-ref", &format!("{KEPT}{name}/{commit}"), commit]).await?;
    }
    Ok(())
}

/// Has git forget a worktree that is empty.
async fn finish(git: &Git, path: &str, head: Option<&str>, own: &Path, aside: &str) -> Result<()> {
    git.run(["worktree", "remove", "--force", aside]).await?;
    tell_saved(path, head, own)
}

/// Says where the files are that came late, if any did.
fn tell_saved(path: &str, head: Option<&str>, own: &Path) -> Result<()> {
    let saved = own.join(SAVED);
    if fs::symlink_metadata(&saved).is_err() {
        let _ = fs::remove_dir(own);
        return Ok(());
    }
    let recovery = json!({ "version": 1, "path": path, "commit": head, "recoveryPath": saved });
    fs::write(own.join(SAYS), format!("{recovery:#}\n"))?;
    log!("kept files from {path} for recovery at {}: remove this copy after checking it", saved.display());
    Ok(())
}

/// The branch goes if it is where it was and no worktree has it. Who asks passed the gate.
async fn forget(git: &Git, project: &Project, branch: &str, head: &str, rule: Branch) -> Result<bool> {
    if listed::read(&project.path).await?.iter().any(|one| one.branch.as_deref() == Some(branch)) {
        return Ok(false);
    }
    let own = format!("refs/heads/{branch}");
    if rule == Branch::Proved {
        return Ok(git.ask(["update-ref", "-d", &own, head]).await?.is_some());
    }
    let format = "--format=%(refname)%00%(objectname)%00%(symref)";
    let others = ["--no-replace-objects", "for-each-ref", format, "--contains", head, "refs/heads/", "refs/remotes/"];
    let others = git.line(others).await?;
    let witness = others.lines().map(|line| line.split('\0').collect::<Vec<_>>()).find_map(|fields| match fields[..] {
        [name, commit, ""] if name != own => Some((name.to_string(), commit.to_string())),
        _ => None,
    });
    let Some((name, commit)) = witness else { return Ok(false) };
    // Git holds the other branch where it is while this one goes.
    let change = format!("verify {name} {commit}\noption no-deref\ndelete {own} {head}\n");
    Ok(git.finish(["update-ref", "--stdin"], change.as_bytes()).await?.status.success())
}

/// Goes on with the removals another core did not finish, for who passed the gate: one that had begun to empty its
/// folder ends it, and any other folder goes back where it was.
pub(super) async fn resume(app: &'static App, project: &Project, all: &[Listed]) -> Result<bool> {
    let mut any = false;
    for one in all.iter().filter(|one| is_aside(&one.path)) {
        let own = Path::new(&one.path).parent().unwrap_or(Path::new(&one.path));
        let name = own.file_name().unwrap_or_default().to_string_lossy().replacen(ASIDE, "", 1);
        let path = own.with_file_name(name).to_string_lossy().into_owned();
        if app.worktrees.leaving.lock().contains(&key(&path)) {
            continue;
        }
        let git = Git::at(&project.path).of_person().within(CHECKOUT);
        // All of it went at once.
        if own.is_dir() && fs::symlink_metadata(&one.path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound) {
            finish(&git, &path, one.head.as_deref(), own, &one.path).await?;
            any = true;
            continue;
        }
        if !Path::new(&one.path).join(".git").is_file() {
            continue;
        }
        seed::thaw(Path::new(&one.path));
        let at = Git::at(&one.path);
        let left = Leftovers::of(&at).await?;
        let began = !left.changed.is_empty() && left.changed.iter().all(|(state, _)| state == " D");
        if began && left.untracked.is_empty() {
            clear(&at, &path, &one.path, true, true).await?;
            finish(&git, &path, one.head.as_deref(), own, &one.path).await?;
        } else if fs::symlink_metadata(&path).is_err() {
            git.run(["worktree", "move", &one.path, &path]).await?;
            let _ = fs::remove_dir(own);
        }
        any = true;
    }
    Ok(any)
}

/// Goes on with the removal of a worktree that left nothing, if its folder is not there and a core ended in the middle.
/// Gives the worktree once it is gone, with its branch.
pub(super) async fn over(app: &'static App, project: &Project, thread: &Thread, start: &str) -> Result<Option<Listed>> {
    let path = &thread.cwd;
    let Some(branch) = thread.branch.as_ref().filter(|_| !Path::new(path).exists()) else { return Ok(None) };
    let _alone = gate(app, &project.path).await;
    resume(app, project, &listed::read(&project.path).await?).await?;
    let all = listed::read(&project.path).await?;
    if Path::new(path).exists() || all.iter().any(|one| one.branch.as_ref() == Some(branch)) {
        return Ok(None);
    }
    let (git, own) = (Git::at(&project.path), format!("refs/heads/{branch}"));
    let is_gone = match commit(&git, &own).await? {
        Some(at) if at == start => {
            let goes = async || Ok::<_, Error>(git.ask(["update-ref", "-d", &own, start]).await?.is_some());
            goes().await? || unlock(&git, branch).await && goes().await?
        }
        // One with commits is told as it is.
        Some(_) => false,
        None => true,
    };
    let one = || Listed {
        path: path.clone(),
        key: key(path),
        head: None,
        branch: Some(branch.clone()),
        locked: None,
        is_main: false,
    };
    Ok(is_gone.then(one))
}

/// What came late in the worktrees that are kept in a folder.
pub(super) fn saved(root: &Path) -> Vec<Recovery> {
    let entries = fs::read_dir(root).into_iter().flatten().flatten();
    let own = entries.filter(|entry| entry.file_name().to_string_lossy().starts_with(ASIDE)).map(|entry| entry.path());
    own.filter_map(|own| {
        let says = serde_json::from_slice::<Recovery>(&fs::read(own.join(SAYS)).ok()?).ok()?;
        Path::new(&says.recovery_path).exists().then_some(says)
    })
    .collect()
}

/// When git last wrote something of a worktree, if its `.git` file can be read.
pub(super) fn touched(path: &str) -> Option<Time> {
    let marker = Path::new(path).join(".git");
    let store = fs::read_to_string(&marker).ok()?;
    let store = Path::new(path).join(store.lines().find_map(|line| line.strip_prefix("gitdir:"))?.trim());
    let files = [marker, store.join("HEAD"), store.join("index"), store.join("logs/HEAD")];
    let times = files.iter().filter_map(|file| fs::metadata(file).ok()?.modified().ok());
    let newest = times.max()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some(Time(newest.as_millis() as i64))
}
