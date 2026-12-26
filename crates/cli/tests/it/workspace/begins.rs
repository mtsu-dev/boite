//! Where a worktree is made, from which commit, and what its branch is called.

use super::{add_project, converse};
use crate::{
    core::{Core, Folder, git, repository, soon, write},
    titles::named,
};
use api::{
    composer::{Expect, Prepare},
    projects::Project,
    threads::{self, Thread},
    turns::TurnStatus,
    worktrees::{self, Start},
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::time::sleep;

async fn in_worktree(core: &Core, project: &Project) -> Thread {
    converse(core, project, json!({ "title": "Fix the login", "worktree": {} })).await.unwrap()
}

/// A repository on a branch that nobody else has, and its remote, whose default branch got a commit since they met.
fn behind(folder: &Folder) -> (PathBuf, PathBuf) {
    let path = repository(folder);
    let remote = folder.path().join("remote");
    git(folder.path(), &["clone", "-q", &path.to_string_lossy(), "remote"]);
    git(&remote, &["checkout", "-q", "-b", "trunk"]);
    git(&path, &["remote", "add", "origin", &remote.to_string_lossy()]);
    git(&path, &["fetch", "-q", "origin"]);
    git(&path, &["branch", "-q", "--no-track", "trunk", "origin/trunk"]);
    git(&path, &["commit", "-q", "--allow-empty", "-m", "nobody else has it"]);
    git(&remote, &["commit", "-q", "--allow-empty", "-m", "a moment ago"]);
    (path, remote)
}

#[tokio::test]
async fn a_worktree_starts_from_what_the_remote_has_now() {
    let folder = Folder::new();
    let (path, remote) = behind(&folder);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let known = git(&path, &["rev-parse", "trunk"]);
    core.ask::<Expect>(json!({ "projectId": project.id })).await;
    let (one, two) = tokio::join!(in_worktree(&core, &project), in_worktree(&core, &project));
    let newest = Start { commit: git(&remote, &["rev-parse", "HEAD"]), fallback: None, diverged: None };
    assert_eq!([one.worktree_start, two.worktree_start], [Some(newest.clone()), Some(newest)]);
    assert_eq!(git(&path, &["rev-parse", "trunk"]), known, "no branch of the person moves");
    core.stop().await;
}

#[tokio::test]
async fn a_worktree_starts_from_what_was_last_seen_of_a_remote_that_is_away() {
    let folder = Folder::new();
    let (path, _) = behind(&folder);
    git(&path, &["fetch", "-q", "origin"]);
    git(&path, &["remote", "set-head", "origin", "trunk"]);
    git(&path, &["remote", "set-url", "origin", &folder.path().join("away").to_string_lossy()]);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let tip = |of: &str| git(&path, &["rev-parse", of]);
    let start = in_worktree(&core, &project).await.worktree_start.unwrap();
    let newer = Start { commit: tip("origin/trunk"), fallback: Some("origin/trunk".into()), diverged: Some(false) };
    assert_eq!(start, newer, "it is ahead of the branch here");
    git(&path, &["checkout", "-q", "trunk"]);
    git(&path, &["commit", "-q", "--allow-empty", "-m", "not pushed"]);
    let start = in_worktree(&core, &project).await.worktree_start.unwrap();
    let own = Start { commit: tip("trunk"), fallback: Some("trunk".into()), diverged: Some(true) };
    assert_eq!(start, own, "both have what the other has not");
    core.stop().await;
}

/// The remote of a repository, which answers nobody before `open` is there.
struct Slow {
    remote: PathBuf,
    asked: PathBuf,
    open: PathBuf,
}

impl Slow {
    fn of(folder: &Folder, path: &Path) -> Self {
        let at = |name: &str| folder.path().join(name);
        let of = Self { remote: at("remote"), asked: at("asked"), open: at("open") };
        git(folder.path(), &["clone", "-q", &path.to_string_lossy(), "remote"]);
        let [remote, asked, open, script] =
            [&of.remote, &of.asked, &of.open, &at("ssh.sh")].map(|path| path.to_string_lossy().replace('\\', "/"));
        let wait = format!("until [ -e '{open}' ]; do sleep 0.05; done");
        fs::write(&script, format!("echo one >> '{asked}'\n{wait}\nexec git upload-pack '{remote}'\n")).unwrap();
        git(path, &["config", "ssh.variant", "simple"]);
        git(path, &["config", "core.sshCommand", &format!("sh '{script}'")]);
        git(path, &["remote", "add", "origin", "ssh://there/remote"]);
        of
    }

    fn asked(&self) -> usize {
        fs::read_to_string(&self.asked).unwrap_or_default().lines().count()
    }
}

#[tokio::test]
async fn a_message_pasted_and_sent_starts_from_what_the_remote_said_before() {
    let folder = Folder::new();
    let path = repository(&folder);
    let slow = Slow::of(&folder, &path);
    git(&slow.remote, &["commit", "-q", "--allow-empty", "-m", "a moment ago"]);
    fs::write(&slow.open, "").unwrap();
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    core.ask::<Expect>(json!({ "projectId": project.id })).await;
    let asked = slow.asked();
    fs::remove_file(&slow.open).unwrap();
    let start = in_worktree(&core, &project).await.worktree_start.unwrap();
    let newest = git(&slow.remote, &["rev-parse", "HEAD"]);
    assert_eq!(start, Start { commit: newest, fallback: None, diverged: None });
    assert_eq!(slow.asked(), asked, "nobody asks it again");
    core.stop().await;
}

#[tokio::test]
async fn who_sends_before_the_remote_answers_does_not_wait_for_it() {
    let folder = Folder::new();
    let path = repository(&folder);
    let slow = Slow::of(&folder, &path);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let account = core.account("echo").await.unwrap().id;
    let chosen = json!({
        "projectId": project.id, "providerId": "echo", "accountId": account, "worktree": {}, "preparationId": "pasted-1",
    });
    let sent = async {
        soon("the remote is asked", async || slow.asked() > 0).await;
        core.ask::<threads::Create>(chosen.clone()).await.read().unwrap()
    };
    let (ready, thread) = tokio::join!(core.ask::<Prepare>(chosen.clone()), sent);
    assert_eq!(thread.id, ready.thread_id, "it is the one that was being made");
    let known =
        Start { commit: git(&path, &["rev-parse", "HEAD"]), fallback: Some("main".into()), diverged: Some(false) };
    assert_eq!(thread.worktree_start.as_ref(), Some(&known));
    assert_eq!(slow.asked(), 1, "its question goes on");
    // It has nothing else, and the conversation says no more that it did not answer.
    fs::write(&slow.open, "").unwrap();
    let confirmed = Some(Start { fallback: None, diverged: None, ..known });
    let is_so = |row: Thread| row.id == thread.id && row.worktree_start == confirmed;
    core.hear::<threads::Updated>(|event| event.0.read().is_ok_and(is_so)).await;
    core.stop().await;
}

/// The choice changed twice while the first one was being made.
#[tokio::test]
async fn who_sends_before_the_first_draft_is_there_waits_for_no_remote() {
    let folder = Folder::new();
    let path = repository(&folder);
    let slow = Slow::of(&folder, &path);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let account = core.account("echo").await.unwrap().id;
    let chosen = |id: &str| {
        json!({
            "projectId": project.id, "providerId": "echo", "accountId": account, "worktree": {}, "preparationId": id,
        })
    };
    let sent = async {
        soon("the remote is asked", async || slow.asked() > 0).await;
        let between = core.ask::<Prepare>(chosen("pasted-2"));
        let last = async {
            sleep(Duration::from_millis(150)).await;
            core.ask::<Prepare>(chosen("pasted-3")).await
        };
        let sent = async {
            sleep(Duration::from_millis(300)).await;
            let since = Instant::now();
            let thread = core.ask::<threads::Create>(chosen("pasted-3")).await.read().unwrap();
            (thread, since.elapsed())
        };
        tokio::join!(between, last, sent)
    };
    let (_, (_, ready, (thread, took))) = tokio::join!(core.ask::<Prepare>(chosen("pasted-1")), sent);
    assert_eq!(thread.id, ready.thread_id, "it is the one that came last");
    // Each of the three would wait for 2.5 s.
    assert!(took < Duration::from_secs(4), "{took:?}");
    fs::write(&slow.open, "").unwrap();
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
