//! Worktrees that go again, for nobody ever got them.

use super::{CHECKOUT, gate, listed, make::Made};
use crate::{
    App,
    error::{Result, refuse},
    files,
    git::Git,
    logs,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::{sleep, timeout};

/// How long a git that gives up has to erase what it made.
const GIVES_UP: Duration = Duration::from_secs(60);

/// Takes one away again that nobody got, with its branch. It stays when there is something in it.
pub async fn undo(app: &'static App, project: &str, made: &Made) -> Result<()> {
    let folder = Path::new(&made.path);
    // Another may get the same name as soon as it is gone. Until then, who wants one of another name waits for nobody.
    if is_part(folder) {
        stays_part(folder).await?;
    }
    let _alone = gate(app, project).await;
    take_back(&Git::at(project).of_person().within(CHECKOUT), project, made).await
}

pub(super) async fn take_back(git: &Git, project: &str, made: &Made) -> Result<()> {
    let folder = Path::new(&made.path);
    // Git locks one until all its files are there: a core that stopped then left a part of them.
    let own = listed::key(folder);
    let is_part = |one: &listed::Listed| one.key == own && one.locked.as_deref() == Some("initializing");
    if listed::read(project).await.is_ok_and(|all| all.iter().any(is_part)) {
        clear(git, &made.path).await?;
    } else if folder.exists() {
        git.run(["worktree", "remove", &made.path]).await?;
    }
    // The repository may be gone, and its branch with it.
    let _ = git.ask(["update-ref", "-d", &format!("refs/heads/{}", made.branch), &made.start.commit]).await;
    Ok(())
}

/// Takes one away whose files are not all there.
pub(super) async fn clear(git: &Git, path: &str) -> Result<()> {
    if git.ask(["worktree", "remove", "--force", "--force", path]).await?.is_none() {
        match tokio::fs::remove_dir_all(path).await {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        // It may know nothing of it any more.
        git.ask(["worktree", "unlock", path]).await?;
        git.run(["worktree", "prune"]).await?;
    }
    Ok(())
}

/// Takes away the locks that a git of an earlier core left on a branch when it was killed in the middle of a change: no
/// other gets past them. Says whether there were any.
pub(super) async fn unlock(git: &Git, branch: &str) -> bool {
    let own = format!("refs/heads/{branch}.lock");
    let places = ["rev-parse", "--path-format=absolute", "--git-path", &own, "--git-path", "packed-refs.lock"];
    let said = git.ask(places).await.ok().flatten().unwrap_or_default();
    let goes = |lock: &str| {
        // One of now is that of a git at work.
        let is_left = fs::metadata(lock).is_ok_and(|lock| files::modified(&lock) < logs::started());
        is_left && fs::remove_file(lock).is_ok()
    };
    let Some((own, all)) = said.split_once('\n') else { return false };
    let was_locked = goes(own);
    // Whoever deletes a branch holds back all others that do.
    let _ = was_locked && goes(all);
    was_locked
}

/// Whether git has yet to put files there: it locks a worktree until it has them all.
pub fn is_part(folder: &Path) -> bool {
    let Some(store) = store(folder) else { return false };
    fs::read_to_string(store.join("locked")).is_ok_and(|why| why.trim_end() == "initializing")
}

/// Where git keeps what it knows of this worktree alone.
pub(super) fn store(folder: &Path) -> Option<PathBuf> {
    let link = fs::read_to_string(folder.join(".git")).ok()?;
    Some(folder.join(link.trim_end().strip_prefix("gitdir: ")?))
}

/// The same once nobody is at it: git outlives a core that crashed, and then has the rest or gives up. To remake one that
/// it still works on has it take the new one away.
pub(super) async fn stays_part(folder: &Path) -> Result<bool> {
    let look = || sleep(Duration::from_millis(200));
    let over = async {
        // Git is in no folder of it for an instant, before its files come and after them.
        let mut alone = 0;
        while is_part(folder) && alone < 2 {
            alone = if host::is_worked_in(folder) { 0 } else { alone + 1 };
            look().await;
        }
    };
    if timeout(CHECKOUT, over).await.is_err() {
        refuse!(
            "{} lacks some of its files, and a program still works in it, most likely git: send this again once that one \
             is done, or end it",
            folder.display()
        );
    }
    if is_part(folder) {
        return Ok(true);
    }
    // One that gives up takes its lock away first, then all else it knows of the worktree, and the files last. It has
    // an index only once it has all files.
    let gone = async {
        while folder.is_dir() && !store(folder).is_some_and(|store| store.join("index").exists()) {
            look().await;
        }
    };
    Ok(timeout(GIVES_UP, gone).await.is_err())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env::temp_dir;

    #[tokio::test]
    async fn a_git_that_gives_up_is_waited_for_until_its_files_are_gone() {
        let place = temp_dir().join(format!("boite-gives-up-{}", std::process::id()));
        let (folder, store) = (place.join("folder"), place.join("store"));
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&store).unwrap();
        fs::write(folder.join(".git"), format!("gitdir: {}\n", store.display())).unwrap();
        fs::write(store.join("locked"), "initializing\n").unwrap();
        assert!(stays_part(&folder).await.unwrap(), "nobody is at it");

        fs::remove_file(store.join("locked")).unwrap();
        fs::write(store.join("index"), "").unwrap();
        assert!(!stays_part(&folder).await.unwrap(), "it has them all");

        fs::remove_dir_all(&store).unwrap();
        let waits = async { (stays_part(&folder).await.unwrap(), folder.exists()) };
        let gives_up = async {
            sleep(Duration::from_millis(600)).await;
            fs::remove_dir_all(&folder).unwrap();
        };
        assert_eq!(tokio::join!(waits, gives_up).0, (false, false), "its files were still going");
        fs::remove_dir_all(place).unwrap();
    }
}
