//! Where a worktree is made, from which commit, and what its branch is called.

use super::{add_project, converse};
use crate::{
    core::{Core, Folder, git, repository, write},
    titles::named,
};
use api::{
    projects::Project,
    threads::{self, Thread},
    turns::TurnStatus,
    worktrees::{self, Start},
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

async fn in_worktree(core: &Core, project: &Project) -> Thread {
    converse(core, project, json!({ "title": "Fix the login", "worktree": {} })).await.unwrap()
}

#[tokio::test]
async fn a_worktree_starts_from_what_the_remote_has_now() {
    let folder = Folder::new();
    let path = repository(&folder);
    let remote = folder.path().canonicalize().unwrap().join("remote");
    git(folder.path(), &["clone", "-q", &path.to_string_lossy(), "remote"]);
    git(&remote, &["checkout", "-q", "-b", "trunk"]);
    git(&path, &["remote", "add", "origin", &remote.to_string_lossy()]);
    git(&path, &["fetch", "-q", "origin"]);
    git(&path, &["branch", "-q", "--no-track", "trunk", "origin/trunk"]);
    git(&path, &["commit", "-q", "--allow-empty", "-m", "nobody else has it"]);
    git(&remote, &["commit", "-q", "--allow-empty", "-m", "a moment ago"]);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;

    let tip = |of: &str| git(&path, &["rev-parse", of]);
    let newest = Start { commit: git(&remote, &["rev-parse", "HEAD"]), fallback: None, diverged: None };
    let known = tip("trunk");
    let (one, two) = tokio::join!(in_worktree(&core, &project), in_worktree(&core, &project));
    assert_eq!([one.worktree_start, two.worktree_start], [Some(newest.clone()), Some(newest.clone())]);
    assert_eq!(tip("trunk"), known, "no branch of the person moves");

    // Nobody answers there: what was last seen of it is newer than the branch here.
    git(&path, &["remote", "set-head", "origin", "trunk"]);
    git(&path, &["remote", "set-url", "origin", &folder.path().join("away").to_string_lossy()]);
    git(&path, &["update-ref", "refs/remotes/origin/trunk", &newest.commit]);
    let start = in_worktree(&core, &project).await.worktree_start.unwrap();
    assert_eq!(start, Start { fallback: Some("origin/trunk".into()), diverged: Some(false), ..newest });
    git(&path, &["checkout", "-q", "trunk"]);
    git(&path, &["commit", "-q", "--allow-empty", "-m", "not pushed"]);
    let start = in_worktree(&core, &project).await.worktree_start.unwrap();
    let own = Start { commit: tip("trunk"), fallback: Some("trunk".into()), diverged: Some(true) };
    assert_eq!(start, own, "both have what the other has not");
    core.stop().await;
}

#[tokio::test]
async fn the_folder_of_the_worktrees_is_none_that_git_shows() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let first = in_worktree(&core, &project).await;
    let ignored = path.join(".boite/.gitignore");
    assert_eq!(fs::read_to_string(&ignored).unwrap(), "*\n");
    // Somebody cleans the project, or writes a list of their own.
    fs::remove_file(&ignored).unwrap();
    assert_eq!(core.turn(first.id, "hello").await.status, TurnStatus::Done);
    assert_eq!(fs::read_to_string(&ignored).unwrap(), "*\n");
    fs::write(&ignored, "# mine\n*\n").unwrap();
    in_worktree(&core, &project).await;
    assert_eq!(fs::read_to_string(&ignored).unwrap(), "# mine\n*\n");

    // All in one folder, which is in the project here and has letters that git reads as a pattern.
    let shared = path.join("shared [work] !");
    core.set(json!({ "worktreeStorage": { "mode": "shared", "directory": shared } })).await;
    let there = in_worktree(&core, &project).await;
    assert_eq!(Path::new(&there.cwd).parent().unwrap(), shared.join(format!("project-{}", project.id)));
    assert_eq!(core.row(first.id).await.cwd, first.cwd, "those there are stay");
    assert_eq!(git(&path, &["status", "--porcelain"]), "");
    core.set(json!({ "worktreeStorage": { "mode": "project", "directory": shared } })).await;
    let back = in_worktree(&core, &project).await;
    assert!(Path::new(&back.cwd).starts_with(path.join(".boite/worktrees")));
    let list = core.ask::<worktrees::List>(json!({ "projectId": project.id })).await;
    assert!(list.iter().any(|one| one.branch == there.branch), "one in the other folder is listed as well");
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_leads_elsewhere_gets_nothing_but_worktrees() {
    let folder = Folder::new();
    let path = repository(&folder);
    let elsewhere: PathBuf = folder.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, path.join(".boite")).unwrap();
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = in_worktree(&core, &project).await;
    assert!(Path::new(&thread.cwd).join(".git").exists());
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);
    core.stop().await;
}

#[tokio::test]
async fn a_branch_is_named_once_and_not_when_somebody_knows_it() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    git(&path, &["branch", "boite/fix-the-login"]);
    let mut made = vec![];
    for _ in 0..3 {
        made.push(in_worktree(&core, &project).await);
    }
    let own = converse(&core, &project, json!({ "worktree": { "branch": "boite/wt-mine" } })).await.unwrap();
    let both = converse(&core, &project, json!({ "worktree": {}, "cwd": project.path })).await.unwrap_err();
    assert_eq!(both.message, "cwd and worktree exclude each other: a worktree is the working directory");
    made.push(own);
    let [free, renamed, pushed, own] = &made[..] else { unreachable!() };
    write(Path::new(&free.cwd), "pending.txt", "not committed");
    git(Path::new(&renamed.cwd), &["branch", "-m", "by-its-agent"]);
    let known = pushed.branch.clone().unwrap();
    git(&path, &["update-ref", &format!("refs/remotes/origin/{known}"), "HEAD"]);
    for (thread, branch) in
        [(free, "boite/fix-the-login-2"), (renamed, "by-its-agent"), (pushed, &*known), (own, "boite/wt-mine")]
    {
        core.subscribe(thread.id).await;
        core.turn(thread.id, "Fix the login").await;
        let row = match core.row(thread.id).await {
            row if row.title.starts_with("Echo") => row,
            _ => named(&mut core, 2).await,
        };
        assert_eq!((&*row.title, &row.cwd), ("Echo: Fix the login", &thread.cwd));
        assert_eq!(git(Path::new(&row.cwd), &["branch", "--show-current"]), branch);
    }
    assert_eq!(core.row(free.id).await.branch.as_deref(), Some("boite/fix-the-login-2"));
    assert_eq!(fs::read_to_string(Path::new(&free.cwd).join("pending.txt")).unwrap(), "not committed");
    core.stop().await;
}

#[tokio::test]
async fn a_worktree_that_a_script_removed_comes_back_with_its_commits() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = in_worktree(&core, &project).await;
    core.ask::<threads::Update>(json!({ "threadId": thread.id, "title": "Mine" })).await;
    git(Path::new(&thread.cwd), &["commit", "-q", "--allow-empty", "-m", "work to keep"]);
    let head = git(Path::new(&thread.cwd), &["rev-parse", "HEAD"]);
    git(&path, &["worktree", "remove", &thread.cwd]);
    assert_eq!(core.turn(thread.id, "still there?").await.status, TurnStatus::Done);
    assert_eq!(git(Path::new(&thread.cwd), &["rev-parse", "HEAD"]), head);
    assert_eq!(git(Path::new(&thread.cwd), &["branch", "--show-current"]), thread.branch.unwrap());
    core.stop().await;
}
