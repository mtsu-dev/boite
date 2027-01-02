//! The worktrees of conversations: made, listed, brought back, and removed once nothing in them is missing elsewhere.

use super::{add_project, converse};
use crate::{
    commands::boite,
    core::{Core, Folder, git, repository, soon, write},
};
use api::{
    ThreadId, Time,
    projects::Project,
    providers, questions,
    resources::KillTree,
    threads::{self, Thread},
    turns,
    turns::TurnStatus,
    worktrees::{self, Action, Item, RemovedBecause, Worktree},
};
use serde_json::json;
use std::{fs, path::Path};

pub async fn archive(core: &Core, thread: ThreadId) {
    core.ask::<threads::Archive>(json!({ "threadId": thread })).await;
}

pub async fn worktrees(core: &Core, project: &Project) -> Vec<Worktree> {
    core.ask::<worktrees::List>(json!({ "projectId": project.id })).await
}

/// What the cleanup says of the worktree at `path`, or does with it.
pub async fn weighed(core: &Core, apply: bool, path: &str) -> Item {
    let report = core.ask::<worktrees::Cleanup>(json!({ "apply": apply })).await;
    let found = report.items.iter().find(|item| item.path == path).cloned();
    found.unwrap_or_else(|| panic!("nothing is said of {path}: {:?}", report.items))
}

/// Everybody put away has been so for long.
pub fn long_ago(folder: &Folder) {
    let sql = "UPDATE threads SET data = json_set(data, '$.archivedAt', 1, '$.updatedAt', 1) WHERE archived";
    folder.journal().execute(sql, []).unwrap();
}

#[tokio::test]
async fn a_conversation_has_a_worktree_until_nothing_in_it_is_missing_elsewhere() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let worktree = |branch: &str| json!({ "worktree": { "branch": branch } });

    let clean = converse(&core, &project, json!({ "title": "Fix the Login!", "worktree": {} })).await.unwrap();
    let branch = clean.branch.clone().unwrap();
    let name = Path::new(&clean.cwd).file_name().unwrap().to_string_lossy();
    assert!(branch.starts_with("boite/wt-") && branch.ends_with(&*name), "{branch} in {name}");
    assert_eq!(clean.worktree_start.unwrap().commit, git(&path, &["rev-parse", "HEAD"]));
    assert_eq!(git(Path::new(&clean.cwd), &["branch", "--show-current"]), branch);
    assert_eq!(git(&path, &["status", "--porcelain"]), "", "the project does not see its worktrees");
    let committed = converse(&core, &project, worktree("committed")).await.unwrap();
    let dirty = converse(&core, &project, worktree("dirty")).await.unwrap();
    let gone = converse(&core, &project, worktree("gone")).await.unwrap();
    for (name, why) in [
        ("dirty", format!("branch dirty already exists in {}", path.display())),
        ("two words", "\"two words\" is not a branch name: no spaces, not empty".into()),
        ("no..name", "\"no..name\" is not a branch name that git takes".into()),
        (&"b".repeat(49), "branch must be at most 48 characters; received 49".into()),
    ] {
        assert_eq!(converse(&core, &project, worktree(name)).await.unwrap_err().message, why);
    }

    for thread in [&committed, &gone] {
        write(Path::new(&thread.cwd), "work.txt", "committed");
        git(Path::new(&thread.cwd), &["add", "."]);
        git(Path::new(&thread.cwd), &["commit", "-q", "-m", thread.branch.as_ref().unwrap()]);
    }
    fs::remove_dir_all(&gone.cwd).unwrap();
    write(Path::new(&dirty.cwd), "work.txt", "nowhere else");
    let state = |list: &[Worktree], id| {
        let found = list.iter().find(|worktree| worktree.thread_id == Some(id)).unwrap();
        (found.dirty, found.unmerged, found.missing)
    };
    let list = worktrees(&core, &project).await;
    let states = [clean.id, committed.id, dirty.id, gone.id].map(|id| state(&list, id));
    assert_eq!(states, [(false, false, false), (false, true, false), (true, false, false), (false, true, true)]);

    let removal = |force: bool| json!({ "projectId": project.id, "path": dirty.cwd, "force": force });
    core.refused::<worktrees::Remove>(removal(true)).await;
    assert_eq!(weighed(&core, true, &clean.cwd).await.action, Action::Keep, "somebody works in it");
    for thread in [clean.id, committed.id, dirty.id, gone.id] {
        archive(&core, thread).await;
    }
    core.refused::<worktrees::Remove>(removal(false)).await;
    let soon = weighed(&core, true, &clean.cwd).await;
    assert_eq!(soon.reason, "a thread in it was put away less than an hour ago");

    long_ago(&folder);
    let planned = boite(&folder, &["projects", "cleanup"]).unwrap();
    for line in [
        format!("remove worktree {} ({branch}): put away, nothing left that another branch lacks\n", clean.cwd),
        format!("keep worktree {} (dirty): 1 untracked (work.txt)\n", dirty.cwd),
        "1 to remove, 1 to retire (branch kept), 2 kept; planned.\nRun boite projects cleanup apply to do it.".into(),
    ] {
        assert!(planned.contains(&line), "{line:?} is not in:\n{planned}");
    }
    assert!(Path::new(&clean.cwd).exists(), "nobody asked for more than the plan");
    let done = boite(&folder, &["projects", "cleanup", "apply"]).unwrap();
    assert!(done.contains("2 kept; done."), "{done}");
    assert!(!Path::new(&clean.cwd).exists() && !Path::new(&committed.cwd).exists());
    let removed = core.row(clean.id).await.worktree_removed.unwrap();
    assert_eq!((removed.reason, removed.branch_deleted), (RemovedBecause::Clean, true));
    assert_eq!(git(&path, &["branch", "--list", &branch]), "");
    assert_eq!(git(&path, &["show", "committed:work.txt"]), "committed");
    let why = weighed(&core, true, &gone.cwd).await.reason;
    assert_eq!(why, "its folder is gone; its registration stays for `git worktree prune`");

    assert_eq!(boite(&folder, &["projects", "recoveries"]).unwrap().trim(), "No worktree recoveries.");
    assert!(core.ask::<worktrees::Remove>(removal(true)).await.branch_deleted);
    let kept = core.call::<worktrees::Recoveries>(api::Empty {}).await;
    let [kept] = &kept[..] else { panic!("{kept:?}") };
    assert_eq!(git(&path, &["show", &format!("{}:work.txt", kept.recovery_path)]), "nowhere else");
    assert_eq!(kept.path, dirty.cwd);
    let line = format!("{} (from {}, {})", kept.recovery_path, dirty.cwd, kept.commit.as_ref().unwrap());
    assert_eq!(boite(&folder, &["projects", "recoveries"]).unwrap().trim(), line);
    core.stop().await;
}

#[tokio::test]
async fn a_worktree_that_somebody_may_still_need_stays() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    write(&path, ".gitignore", "*.log\n");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "ignore logs"]);
    let rules = |when: &str, days| {
        let rules = json!({
            "worktreeKeepWhen": when, "worktreeIdleDays": days,
            "scratchFolders": [], "scratchAfterDays": 7, "scratchKeep": []
        });
        json!({ "storageCleanup": rules })
    };
    core.set(rules("any-local-files", 0)).await;
    let mut made = vec![];
    for branch in ["locked", "detached", "logs", "idle"] {
        made.push(converse(&core, &project, json!({ "worktree": { "branch": branch } })).await.unwrap());
    }
    let [locked, detached, logs, idle] = &made[..] else { unreachable!() };
    git(&path, &["worktree", "lock", "--reason", "on a stick", &locked.cwd]);
    git(Path::new(&detached.cwd), &["checkout", "-q", "--detach"]);
    write(Path::new(&logs.cwd), "run.log", "told once");
    for thread in [locked, detached, logs] {
        archive(&core, thread.id).await;
    }
    long_ago(&folder);
    let busy = format!("1 thread not archived, done or deleted ({})", idle.id);
    for (thread, why) in [
        (locked, "git keeps it locked (on a stick)"),
        (detached, "a detached head: only a worktree on a branch is removed on its own"),
        (logs, "1 ignored (run.log)"),
        (idle, &*busy),
    ] {
        let item = weighed(&core, true, &thread.cwd).await;
        assert_eq!((item.action, &*item.reason), (Action::Keep, why));
    }

    // The owner lets files that git ignores go, and one that nobody used for days.
    core.set(rules("uncommitted-changes", 3)).await;
    assert_eq!(weighed(&core, true, &logs.cwd).await.action, Action::Remove);
    let still = weighed(&core, true, &idle.cwd).await.reason;
    assert_eq!(still, format!("{busy}, idle for 0 of 3 days"));

    let off = json!({ "projectId": project.id, "enabled": false });
    core.ask::<api::projects::SetAutoRemoveWorktrees>(off).await;
    assert!(core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await.items.is_empty());
    let wrong = core.misread::<worktrees::Cleanup>(json!({ "apply": 1 })).await;
    assert_eq!(wrong.message, "storage.cleanup apply must be a boolean");
    core.stop().await;
}

#[tokio::test]
async fn what_is_over_is_cleaned_up_while_nobody_looks() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = converse(&core, &project, json!({ "worktree": {} })).await.unwrap();
    let other = converse(&core, &project, json!({})).await.unwrap();
    archive(&core, thread.id).await;
    long_ago(&folder);
    let due = folder.journal().execute("UPDATE timers SET at = 0 WHERE what = '\"Cleanup\"'", []);
    assert_eq!(due.unwrap(), 1);
    // It sets a timer, so the core looks at them all.
    let later = Time::now().0 + 3_600_000;
    core.ask::<threads::Snooze>(json!({ "threadId": other.id, "until": later })).await;
    soon("its row says that it went", async || core.row(thread.id).await.worktree_removed.is_some()).await;
    assert!(!Path::new(&thread.cwd).exists());

    // It comes back for the next message, from where the project is now.
    git(&path, &["commit", "-q", "--allow-empty", "-m", "later"]);
    core.ask::<threads::Archive>(json!({ "threadId": thread.id, "archived": false })).await;
    core.subscribe(thread.id).await;
    assert_eq!(core.turn(thread.id, "again").await.status, TurnStatus::Done);
    let row = core.row(thread.id).await;
    assert_eq!((row.cwd == thread.cwd, row.worktree_removed), (true, None));
    // Git knows no commit of a branch while it gives it another name.
    soon("its branch has a name", async || !core.row(thread.id).await.branch_naming_pending).await;
    assert_eq!(git(Path::new(&row.cwd), &["log", "-1", "--format=%s"]), "later");
    core.stop().await;
}

/// Takes the folder of a conversation away. On Windows nobody can while its agent works in there.
async fn taken(core: &Core, thread: &Thread) {
    if cfg!(windows) {
        core.ask::<KillTree>(json!({ "threadId": thread.id })).await;
    }
    host::remove_folder(Path::new(&thread.cwd)).unwrap();
}

#[tokio::test]
async fn a_worktree_comes_back_for_the_next_turn_or_a_person_chooses() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = converse(&core, &project, json!({ "worktree": { "branch": "mine" } })).await.unwrap();
    assert_eq!(core.turn(thread.id, "hello").await.status, TurnStatus::Done);

    taken(&core, &thread).await;
    // Where the agent has to go before its folder, a build that goes with it brings a turn of its own.
    let again = if cfg!(windows) { "again" } else { "/leave 600000 the build\nagain" };
    assert_eq!(core.turn(thread.id, again).await.status, TurnStatus::Done);
    assert!(Path::new(&thread.cwd).join("src/main.rs").exists());

    taken(&core, &thread).await;
    git(&path, &["worktree", "prune"]);
    git(&path, &["branch", "-D", "mine"]);
    let again = json!({ "threadId": thread.id, "prompt": "and again" });
    let refused = core.refused::<turns::Start>(again).await;
    assert_eq!(refused.data.unwrap()["reason"], "cwd-gone");
    let row = core.hear::<threads::Updated>(|row| row.0.read().unwrap().folder_gone.is_some()).await.0.read().unwrap();
    let gone = row.folder_gone.unwrap();
    assert_eq!((gone.path, gone.turn_id, gone.worktree), (thread.cwd.clone(), None, true));

    let recover = |action: &str| json!({ "threadId": thread.id, "action": action });
    let still = core.ask::<worktrees::RecoverFolder>(recover("check")).await.read().unwrap();
    assert_eq!(still.folder_gone.unwrap().path, thread.cwd);
    let here = json!({ "threadId": thread.id, "action": "folder", "projectId": project.id });
    let row = core.ask::<worktrees::RecoverFolder>(here).await.read().unwrap();
    assert_eq!((Path::new(&row.cwd), row.folder_gone), (&*path, None));
    soon("the build is over", async || core.row(thread.id).await.background_work.is_none()).await;
    assert_eq!(core.turn(thread.id, "here now").await.status, TurnStatus::Done);
    core.stop().await;
}

/// What is new in it is counted from there.
#[tokio::test]
async fn a_branch_that_only_the_remote_has_starts_where_it_is_there() {
    let folder = Folder::new();
    let (path, remote) = (repository(&folder), folder.path().join("remote"));
    git(folder.path(), &["clone", "-q", "--bare", &path.to_string_lossy(), "remote"]);
    git(&path, &["remote", "add", "origin", &remote.to_string_lossy()]);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = converse(&core, &project, json!({ "worktree": { "branch": "mine" } })).await.unwrap();
    git(Path::new(&thread.cwd), &["commit", "-q", "--allow-empty", "-m", "work"]);
    let tip = git(Path::new(&thread.cwd), &["rev-parse", "HEAD"]);
    git(&path, &["push", "-q", "origin", "mine"]);
    git(&path, &["worktree", "remove", "--force", &thread.cwd]);
    git(&path, &["branch", "-D", "mine"]);
    // One that is far takes its time, and no other conversation waits for it.
    let far = "touch .git/asked; sleep 4; until [ -e .git/told ]; do sleep 0.1; done; git-upload-pack";
    git(&path, &["config", "remote.origin.uploadpack", far]);

    let asked = json!({ "threadId": thread.id, "action": "worktree" });
    let mut comes = Box::pin(core.ask::<worktrees::RecoverFolder>(asked));
    let others = async {
        soon("the remote is asked", async || path.join(".git/asked").exists()).await;
        converse(&core, &project, json!({ "worktree": { "branch": "other" } })).await.unwrap();
        write(&path, ".git/told", "");
    };
    tokio::select! {
        _ = &mut comes => panic!("the others waited for the remote"),
        () = others => {}
    }
    let row = comes.await.read().unwrap();
    assert_eq!((row.cwd, row.worktree_start.unwrap().commit), (thread.cwd, tip));
    core.stop().await;
}

#[tokio::test]
async fn manual_removal_keeps_an_ignored_worktree() {
    nested_removal(true).await;
}

#[tokio::test]
async fn manual_removal_keeps_an_independent_repository() {
    nested_removal(false).await;
}

async fn nested_removal(linked: bool) {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".git/info/exclude", "/cache/\n");
    git(&path, &["worktree", "add", "-b", "outer", "../Outer"]);
    let outer = folder.path().join("Outer");
    let inner = outer.join("cache").join("node_modules").join("inner");
    if linked {
        git(&path, &["worktree", "add", "-b", "inner", inner.to_str().unwrap()]);
    } else {
        git(&path, &["init", "-q", inner.to_str().unwrap()]);
    }
    write(&inner, "notes", "only copy");
    assert_eq!(git(&outer, &["status", "--porcelain"]), "");
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let alias = folder.path().join("alias");
    host::link_folder(&outer, &alias).unwrap();
    let targets = if cfg!(windows) {
        vec![outer.with_file_name("outer").to_string_lossy().replace('\\', "/"), alias.display().to_string()]
    } else {
        vec![alias.display().to_string()]
    };
    for target in &targets {
        for force in [!linked, linked] {
            let removal = json!({ "projectId": project.id, "path": target, "force": force });
            let result = core.attempt::<worktrees::Remove>(removal).await;
            assert!(inner.join("notes").exists(), "lost the only copy (force={force})");
            let problem = result.expect_err("removal must be refused");
            assert!(problem.message.contains(inner.to_str().unwrap()), "{}", problem.message);
            let data = problem.data.unwrap();
            assert_eq!(data["says"], "worktree-nested");
            assert_eq!(data["nested"], json!(inner));
        }
    }
    if !linked {
        host::remove_folder(&outer.join("cache")).unwrap();
        let untracked = outer.join("sub").join("nested");
        git(&path, &["init", "-q", untracked.to_str().unwrap()]);
        write(&untracked, "notes", "only copy");
        let removal = json!({ "projectId": project.id, "path": targets[0], "force": true });
        let problem = core.refused::<worktrees::Remove>(removal.clone()).await;
        assert!(untracked.join("notes").exists(), "lost untracked repository under force");
        assert_eq!(problem.data.unwrap()["nested"], json!(untracked));

        git(&untracked, &["add", "notes"]);
        git(&untracked, &["commit", "-qm", "inner"]);
        git(&outer, &["add", "sub/nested"]);
        let problem = core.refused::<worktrees::Remove>(removal).await;
        assert!(untracked.join("notes").exists(), "lost staged gitlink repository under force");
        assert_eq!(problem.data.unwrap()["nested"], json!(untracked));

        git(&outer, &["rm", "-q", "-f", "--cached", "sub/nested"]);
        host::remove_folder(&outer.join("sub")).unwrap();
        let tracked = outer.join("src");
        git(&path, &["init", "-q", tracked.to_str().unwrap()]);
        git(&tracked, &["add", "main.rs"]);
        git(&tracked, &["commit", "-qm", "inner"]);
        assert_eq!(git(&outer, &["status", "--porcelain"]), "");
        for force in [false, true] {
            let removal = json!({ "projectId": project.id, "path": targets[0], "force": force });
            let problem = core.refused::<worktrees::Remove>(removal).await;
            assert!(tracked.join(".git").exists(), "lost repository inside tracked folder (force={force})");
            assert_eq!(problem.data.unwrap()["nested"], json!(tracked));
        }
    }
    core.stop().await;
}

#[tokio::test]
async fn manual_removal_keeps_a_bare_repository() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".git/info/exclude", "/cache/\n");
    git(&path, &["worktree", "add", "-b", "outer", "../Outer"]);
    let outer = folder.path().join("Outer");
    let ignored = outer.join("cache").join("bare.git");
    git(&path, &["init", "--bare", "-q", ignored.to_str().unwrap()]);
    assert_eq!(git(&outer, &["status", "--porcelain"]), "");
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;

    for force in [false, true] {
        let removal = json!({ "projectId": project.id, "path": outer, "force": force });
        let problem = core.refused::<worktrees::Remove>(removal).await;
        assert!(ignored.join("HEAD").exists(), "lost ignored bare repository (force={force})");
        let data = problem.data.unwrap();
        assert_eq!(data["says"], "worktree-nested");
        assert_eq!(data["nested"], json!(ignored));
    }

    host::remove_folder(&outer.join("cache")).unwrap();
    let untracked = outer.join("sub").join("bare.git");
    git(&path, &["init", "--bare", "-q", untracked.to_str().unwrap()]);
    for force in [false, true] {
        let removal = json!({ "projectId": project.id, "path": outer, "force": force });
        let problem = core.refused::<worktrees::Remove>(removal).await;
        assert!(untracked.join("HEAD").exists(), "lost untracked bare repository (force={force})");
        let data = problem.data.unwrap();
        assert_eq!(data["says"], "worktree-nested");
        assert_eq!(data["nested"], json!(untracked));
    }

    host::remove_folder(&outer.join("sub")).unwrap();
    let tracked = outer.join("src");
    git(&path, &["init", "--bare", "-q", tracked.to_str().unwrap()]);
    for force in [false, true] {
        let removal = json!({ "projectId": project.id, "path": outer, "force": force });
        let problem = core.refused::<worktrees::Remove>(removal).await;
        assert!(tracked.join("HEAD").exists(), "lost bare repository inside tracked folder (force={force})");
        let data = problem.data.unwrap();
        assert_eq!(data["says"], "worktree-nested");
        assert_eq!(data["nested"], json!(tracked));
    }
    core.stop().await;
}

/// Where nothing matches the folder itself, git names what is in it file by file.
#[tokio::test]
async fn manual_removal_keeps_a_bare_repository_that_git_lists_by_its_files() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".git/info/exclude", "/cache/*/*\n");
    git(&path, &["worktree", "add", "-b", "outer", "../Outer"]);
    let outer = folder.path().join("Outer");
    let mirror = outer.join("cache").join("mirror.git");
    git(&path, &["init", "--bare", "-q", mirror.to_str().unwrap()]);
    let status = git(&outer, &["status", "--porcelain", "--ignored=matching"]);
    assert!(status.contains("!! cache/mirror.git/HEAD"), "{status}");
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    for force in [false, true] {
        let removal = json!({ "projectId": project.id, "path": outer, "force": force });
        let problem = core.refused::<worktrees::Remove>(removal).await;
        assert!(mirror.join("HEAD").exists(), "lost the bare repository (force={force})");
        assert_eq!(problem.data.unwrap()["nested"], json!(mirror));
    }
    core.stop().await;
}

/// Its folder was deleted by hand, and git still lists it.
#[tokio::test]
async fn a_worktree_that_is_gone_does_not_hold_the_one_around_it() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".git/info/exclude", "/cache/\n");
    git(&path, &["worktree", "add", "-b", "outer", "../Outer"]);
    let outer = folder.path().join("Outer");
    let inner = outer.join("cache").join("inner");
    git(&path, &["worktree", "add", "-b", "inner", inner.to_str().unwrap()]);
    fs::remove_dir_all(&inner).unwrap();
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    core.ask::<worktrees::Remove>(json!({ "projectId": project.id, "path": outer, "force": false })).await;
    assert!(!outer.exists());
    core.stop().await;
}

#[tokio::test]
async fn manual_removal_allows_a_tracked_bare_fixture() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, "fixtures/bare/HEAD", "ref: refs/heads/main\n");
    write(&path, "fixtures/bare/objects/keep", "");
    write(&path, "fixtures/bare/refs/keep", "");
    git(&path, &["add", "fixtures"]);
    git(&path, &["commit", "-qm", "bare fixture"]);
    git(&path, &["worktree", "add", "-b", "outer", "../Outer"]);
    let outer = folder.path().join("Outer");
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    core.ask::<worktrees::Remove>(json!({ "projectId": project.id, "path": outer, "force": false })).await;
    assert!(!outer.exists(), "worktree with tracked bare fixture should be removed");
    assert!(worktrees(&core, &project).await.is_empty());
    core.stop().await;
}

#[tokio::test]
async fn manual_removal_leaves_a_linked_sibling_alone() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".git/info/exclude", "/cache/\n");
    git(&path, &["worktree", "add", "-b", "outer", "../outer"]);
    git(&path, &["worktree", "add", "-b", "other", "../outer-more"]);
    let outer = folder.path().join("outer");
    let other = folder.path().join("outer-more");
    write(&other, "notes", "only copy");
    fs::create_dir(outer.join("cache")).unwrap();
    host::link_folder(&other, &outer.join("cache/link")).unwrap();
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    core.ask::<worktrees::Remove>(json!({ "projectId": project.id, "path": outer })).await;
    assert_eq!(fs::read_to_string(other.join("notes")).unwrap(), "only copy");
    assert!(!outer.join(".git").exists(), "worktree .git stayed in {}", outer.display());
    assert!(!outer.join("src").exists(), "tracked files stayed in {}", outer.display());
    let listed = worktrees(&core, &project).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(Path::new(&listed[0].path), other.as_path());
    let entries = |dir: &Path| {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    if cfg!(windows) {
        // Git for Windows skips IO_REPARSE_TAG_MOUNT_POINT (junctions) in remove_dir_recurse,
        // leaving only the empty directory chain holding the junction while removing the worktree itself.
        if outer.exists() {
            assert_eq!(entries(&outer), vec!["cache"]);
            assert_eq!(entries(&outer.join("cache")), vec!["link"]);
        }
    } else {
        assert!(!outer.exists(), "outer remained with {:?}", entries(&outer));
    }
    core.stop().await;
}

/// `git status` says nothing of such a file, so nobody hears that it was changed.
#[tokio::test]
async fn manual_removal_keeps_a_change_that_git_was_told_not_to_see() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    for flag in ["--skip-worktree", "--assume-unchanged"] {
        let outer = folder.path().join(&flag[2..]);
        git(&path, &["worktree", "add", "-b", &flag[2..], outer.to_str().unwrap()]);
        let before = fs::read(outer.join("src/main.rs")).unwrap();
        git(&outer, &["update-index", flag, "src/main.rs"]);
        write(&outer, "src/main.rs", "only copy");
        assert_eq!(git(&outer, &["status", "--porcelain"]), "");
        for force in [false, true] {
            let removal = json!({ "projectId": project.id, "path": outer, "force": force });
            let problem = core.refused::<worktrees::Remove>(removal).await;
            let data = problem.data.unwrap();
            assert_eq!((&data["says"], &data["file"]), (&json!("worktree-hidden"), &json!("src/main.rs")));
            assert_eq!(fs::read_to_string(outer.join("src/main.rs")).unwrap(), "only copy");
        }
        // The mark alone, on a file that is as git has it, loses nothing.
        fs::write(outer.join("src/main.rs"), before).unwrap();
        core.ask::<worktrees::Remove>(json!({ "projectId": project.id, "path": outer })).await;
        assert!(!outer.exists());
    }
    core.stop().await;
}

/// A removal by force keeps a commit of what it takes, which has no room for such a file.
#[tokio::test]
async fn manual_removal_keeps_a_file_that_is_too_large_for_a_copy() {
    let folder = Folder::new();
    let path = repository(&folder);
    git(&path, &["worktree", "add", "-b", "outer", "../outer"]);
    let outer = folder.path().join("outer");
    let large = outer.join("src/main.rs");
    fs::File::options().write(true).open(&large).unwrap().set_len((16 << 20) + 1).unwrap();
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let removal = json!({ "projectId": project.id, "path": outer, "force": true });
    let data = core.refused::<worktrees::Remove>(removal.clone()).await.data.unwrap();
    assert_eq!((&data["says"], &data["file"]), (&json!("worktree-uncopied"), &json!("src/main.rs")));
    assert_eq!(fs::metadata(&large).unwrap().len(), (16 << 20) + 1);
    assert!(core.call::<worktrees::Recoveries>(api::Empty {}).await.is_empty());

    write(&outer, "src/main.rs", "small enough");
    core.ask::<worktrees::Remove>(removal).await;
    let kept = core.call::<worktrees::Recoveries>(api::Empty {}).await;
    assert_eq!(git(&path, &["show", &format!("{}:src/main.rs", kept[0].recovery_path)]), "small enough");
    core.stop().await;
}

/// The copies that Boite makes at each turn know nothing of a large file, committed since or not.
#[tokio::test]
async fn a_large_file_that_is_committed_keeps_no_worktree() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = converse(&core, &project, json!({ "worktree": { "branch": "mine" } })).await.unwrap();
    assert_eq!(core.turn(thread.id, "hello").await.status, TurnStatus::Done);
    let cwd = Path::new(&thread.cwd);
    fs::File::create(cwd.join("large.bin")).unwrap().set_len((16 << 20) + 1).unwrap();
    git(cwd, &["add", "."]);
    git(cwd, &["commit", "-q", "-m", "a large one"]);
    write(cwd, "src/main.rs", "changed");
    archive(&core, thread.id).await;
    core.ask::<worktrees::Remove>(json!({ "projectId": project.id, "path": thread.cwd, "force": true })).await;
    assert!(!cwd.exists());
    let kept = core.call::<worktrees::Recoveries>(api::Empty {}).await;
    assert_eq!(git(&path, &["show", &format!("{}:src/main.rs", kept[0].recovery_path)]), "changed");
    core.stop().await;
}

/// Two folders on one branch: a commit in one turns up in the other as a change that takes it back.
#[tokio::test]
async fn a_worktree_does_not_come_back_on_a_branch_that_another_folder_has() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = converse(&core, &project, json!({ "worktree": { "branch": "mine" } })).await.unwrap();
    fs::remove_dir_all(&thread.cwd).unwrap();
    git(&path, &["worktree", "prune"]);
    let other = folder.path().join("other");
    git(&path, &["worktree", "add", "-q", other.to_str().unwrap(), "mine"]);

    let refusals = [
        core.refused::<turns::Start>(json!({ "threadId": thread.id, "prompt": "hello" })).await,
        core.refused::<worktrees::RecoverFolder>(json!({ "threadId": thread.id, "action": "worktree" })).await,
    ];
    for refused in refusals {
        let data = refused.data.unwrap();
        assert_eq!((&data["says"], &data["branch"]), (&json!("branch-elsewhere"), &json!("mine")));
        assert!(Path::new(data["folder"].as_str().unwrap()).ends_with("other"), "{data}");
        assert!(!Path::new(&thread.cwd).exists());
    }
    assert!(core.row(thread.id).await.folder_gone.is_some(), "a person can choose another folder");
    // Git still lists the other one, and nobody works there any more.
    fs::remove_dir_all(&other).unwrap();
    assert_eq!(core.turn(thread.id, "hello").await.status, TurnStatus::Done);
    assert_eq!(git(Path::new(&thread.cwd), &["branch", "--show-current"]), "mine");
    core.stop().await;
}

#[tokio::test]
async fn new_files_count_whatever_git_was_told_to_say_of_them() {
    let folder = Folder::new();
    let path = repository(&folder);
    git(&path, &["config", "status.showUntrackedFiles", "no"]);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = converse(&core, &project, json!({ "worktree": { "branch": "mine" } })).await.unwrap();
    write(Path::new(&thread.cwd), "work.txt", "nowhere else");
    assert!(worktrees(&core, &project).await[0].dirty);
    archive(&core, thread.id).await;
    let removal = json!({ "projectId": project.id, "path": thread.cwd });
    let refused = core.refused::<worktrees::Remove>(removal).await;
    assert_eq!(refused.data.unwrap()["dirty"], true);
    assert!(Path::new(&thread.cwd).join("work.txt").exists());
    core.stop().await;
}

/// Windows lets nobody move a folder that an agent works in.
#[cfg(unix)]
#[tokio::test]
async fn a_turn_that_found_no_folder_goes_on_once_it_is_back() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let (cwd, aside) = (Path::new(&thread.cwd), folder.path().join("aside"));
    let switch = async |core: &Core, enabled: bool| {
        core.ask::<providers::SetEnabled>(json!({ "providerId": "echo", "enabled": enabled })).await;
    };
    let check = json!({ "threadId": thread.id, "action": "check" });
    for can_run in [false, true] {
        core.prompt(thread.id, "/ask Which color?\n/fail spawn ENOENT").await;
        let question = core.hear::<questions::Asked>(|_| true).await.0;
        fs::rename(cwd, &aside).unwrap();
        core.reply(&question, "Red").await;
        let failed = core.next_end(thread.id).await;
        assert_eq!(failed.status, TurnStatus::Error);
        soon("the folder is missed", async || core.row(thread.id).await.folder_gone.is_some()).await;
        let still = core.ask::<worktrees::RecoverFolder>(check.clone()).await.read().unwrap();
        assert_eq!(still.folder_gone.unwrap().turn_id, Some(failed.id));

        switch(&core, can_run).await;
        fs::rename(&aside, cwd).unwrap();
        let back = core.ask::<worktrees::RecoverFolder>(check.clone()).await.read().unwrap();
        assert_eq!((back.folder_gone, back.recovery.is_some()), (None, !can_run), "a person can still resume it");
        if can_run {
            assert_eq!(core.next_end(thread.id).await.status, TurnStatus::Done);
        }
        switch(&core, true).await;
    }
    core.stop().await;
}

/// A folder on a machine that is away takes long to answer. Here links that lead a long way round to the next one stand
/// for it, which only Linux is known to follow that far.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn others_are_answered_while_folders_are_slow_to_find() {
    use api::{Empty, accounts};
    use std::{
        cell::Cell,
        time::{Duration, Instant},
    };

    let folder = Folder::new();
    let path = repository(&folder);
    // On one processor it answers from one thread, so nobody else can step in.
    let words = ["-c", "0", env!("CARGO_BIN_EXE_boite"), "core", "--port", "0"];
    let core = Core::called(Path::new("taskset"), &folder, &words, []).await;
    let project = add_project(&core, &path).await;
    converse(&core, &project, json!({})).await.unwrap();
    let slow = folder.path().join("slow");
    fs::create_dir_all(slow.join("a")).unwrap();
    for link in 0..30 {
        let next = if link == 0 { "a".into() } else { (link - 1).to_string() };
        std::os::unix::fs::symlink("a/../".repeat(700) + &next, slow.join(link.to_string())).unwrap();
    }
    let last = slow.join("29");
    let many = "WITH RECURSIVE some(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM some WHERE n < 50)
                INSERT INTO trash (id, data, root, at)
                SELECT printf('thr_%020d', n), json_set(data, '$.cwd', ?1 || '/' || n), id, 1 FROM threads, some";
    assert_eq!(folder.journal().execute(many, [last.to_str().unwrap()]).unwrap(), 50);

    let (began, is_over) = (Instant::now(), Cell::new(false));
    let look = async {
        let seen = worktrees(&core, &project).await;
        is_over.set(true);
        (seen.len(), began.elapsed())
    };
    let others = async {
        let mut longest = Duration::ZERO;
        while !is_over.get() {
            let asked = Instant::now();
            core.call::<accounts::List>(Empty {}).await;
            longest = longest.max(asked.elapsed());
        }
        longest
    };
    let ((seen, whole), longest) = tokio::join!(look, others);
    assert_eq!(seen, 0);
    assert!(longest < whole / 2, "one waited {longest:?} of the {whole:?} that the folders took");
    core.stop().await;
}
