//! What goes on its own, and what stays because it may be all there is of somebody's work.

use super::{
    add_project, converse,
    worktrees::{archive, long_ago, weighed},
};
use crate::{
    core::{Core, Folder, git, repository, write},
    pulls::{GitHub, link, pull},
};
use api::{
    threads::Thread,
    turns::TurnStatus,
    worktrees::{self, Action, Item, RemovedBecause},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

fn head(folder: &str) -> String {
    git(Path::new(folder), &["rev-parse", "HEAD"])
}

fn commit(folder: &str, name: &str) -> String {
    write(Path::new(folder), name, name);
    git(Path::new(folder), &["add", name]);
    git(Path::new(folder), &["commit", "-q", "-m", name]);
    head(folder)
}

/// A conversation for each branch, in a worktree of its own.
async fn on_branches<const N: usize>(core: &Core, path: &Path, branches: [&str; N]) -> [Thread; N] {
    let project = add_project(core, path).await;
    let mut made = vec![];
    for branch in branches {
        made.push(converse(core, &project, json!({ "worktree": { "branch": branch } })).await.unwrap());
    }
    made.try_into().unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn cleanup_does_not_run_the_signature_program() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let [thread] = on_branches(&core, &path, ["signed"]).await;
    let cwd = Path::new(&thread.cwd);
    let first = git(cwd, &["cat-file", "commit", "HEAD"]);
    let signature = "\ngpgsig -----BEGIN PGP SIGNATURE-----\n test\n -----END PGP SIGNATURE-----\n\n";
    let signed = first.replacen("\n\n", signature, 1);
    write(folder.path(), "commit", format!("{signed}\n"));
    let file = folder.path().join("commit");
    let id = git(cwd, &["hash-object", "-w", "-t", "commit", file.to_str().unwrap()]);
    git(cwd, &["update-ref", "HEAD", &id]);
    git(cwd, &["reset", "--hard", "main"]);
    let program = folder.path().join("verify");
    write(folder.path(), "verify", "#!/bin/sh\n: > \"$0.called\"\n");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    git(cwd, &["config", "gpg.program", program.to_str().unwrap()]);
    git(cwd, &["config", "log.showSignature", "true"]);
    archive(&core, thread.id).await;
    long_ago(&folder);

    let item = weighed(&core, true, &thread.cwd).await;
    assert!(!program.with_extension("called").exists(), "cleanup ran the signature program");
    assert_eq!(item.action, Action::Remove, "{item:?}");
    assert_eq!(git(&path, &["for-each-ref", "--format=%(objectname)", "refs/boite/kept/"]), id);
    core.stop().await;
}

#[tokio::test]
async fn a_pull_request_proves_that_a_branch_is_merged() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let path = repository(&folder);
    let core = github.core(&folder).await;
    let threads = on_branches(&core, &path, ["squashed", "went-on", "applied", "awaited", "awaits"]).await;
    let [squashed, went_on, applied, awaited, awaits] = &threads;
    git(&path, &["remote", "add", "origin", "git@github.com:o/r.git"]);
    let tips = threads.each_ref().map(|thread| commit(&thread.cwd, thread.branch.as_ref().unwrap()));
    let of = |number: u32, branch: &str, tip: &str, state: &str| {
        pull(number, json!({ "headRefName": branch, "headRefOid": tip, "state": state }))
    };
    github.list("branch", &[of(1, "squashed", &tips[0], "MERGED"), of(2, "went-on", &tips[0], "MERGED")]);
    // The same change is in the project, by another commit.
    git(&path, &["cherry-pick", "-x", &tips[2]]);
    // One conversation is over, and another waits for the pull request of its branch.
    github.show(&of(4, "awaited", &tips[3], "OPEN"));
    link(&core, awaits.id, 4).await;
    for thread in [squashed, went_on, applied, awaited] {
        archive(&core, thread.id).await;
    }
    long_ago(&folder);

    let says = |item: &Item| (item.action, item.reason.clone());
    let plan = weighed(&core, false, &squashed.cwd).await;
    let maybe = "put away with commits on no other branch; squashed keeps them (and goes too if a merged pull request \
                 names its head)";
    assert_eq!(says(&plan), (Action::Retire, maybe.into()), "a plan asks nobody");
    let done = core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await.items;
    let of = |thread: &Thread| says(done.iter().find(|item| item.path == thread.cwd).unwrap());
    assert_eq!(of(squashed), (Action::Remove, "pull request #1 merged".into()));
    let kept = |branch: &str| format!("put away with commits on no other branch; {branch} keeps them");
    assert_eq!(of(went_on), (Action::Retire, kept("went-on")), "it was merged with another commit");
    assert_eq!(of(applied), (Action::Retire, kept("applied")));
    assert_eq!(of(awaited).0, Action::Keep, "{:?}", of(awaited));
    assert_eq!(git(&path, &["branch", "--format=%(refname:short)"]), "applied\nawaited\nawaits\nmain\nwent-on");

    let row = core.row(squashed.id).await.worktree_removed.unwrap();
    assert_eq!((row.reason, row.branch_deleted), (RemovedBecause::PrMerged, true));
    assert_eq!(row.pull_request.unwrap().number, 1);
    assert!(core.row(went_on.id).await.worktree_removed.is_none(), "it comes back by itself");
    core.stop().await;
}

#[tokio::test]
async fn what_only_a_worktree_has_is_not_lost_with_it() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".gitignore", "build/\n");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "ignore what is built"]);
    let core = Core::start(&folder).await;
    let threads = on_branches(&core, &path, ["staged", "hidden", "nested", "built", "rewound", "away"]).await;
    let [staged, hidden, nested, built, rewound, away] = &threads;
    write(Path::new(&staged.cwd), "src/main.rs", "staged\n");
    git(Path::new(&staged.cwd), &["add", "."]);
    write(Path::new(&staged.cwd), "src/main.rs", "one\ntwo\n");
    git(Path::new(&hidden.cwd), &["update-index", "--assume-unchanged", "src/main.rs"]);
    write(Path::new(&hidden.cwd), "src/main.rs", "nobody is told\n");
    let own = Path::new(&nested.cwd).join("build/tool");
    fs::create_dir_all(&own).unwrap();
    git(&own, &["init", "-q"]);
    let outside = folder.path().join("outside");
    write(&outside, "dear.txt", "mine");
    fs::create_dir_all(Path::new(&built.cwd).join("build")).unwrap();
    std::os::unix::fs::symlink(&outside, Path::new(&built.cwd).join("build/link")).unwrap();
    let lonely = commit(&rewound.cwd, "lost");
    git(Path::new(&rewound.cwd), &["reset", "-q", "--hard", "HEAD~1"]);
    // Its folder was moved to another disk, which is not here now.
    fs::rename(&away.cwd, folder.path().join("away")).unwrap();
    for thread in &threads {
        archive(&core, thread.id).await;
    }
    long_ago(&folder);

    for thread in [staged, hidden, nested, away] {
        let item = weighed(&core, true, &thread.cwd).await;
        assert_eq!(item.action, Action::Keep, "{item:?}");
        assert!(git(&path, &["worktree", "list"]).contains(&thread.cwd), "{item:?}");
    }
    assert_eq!(fs::read_to_string(Path::new(&hidden.cwd).join("src/main.rs")).unwrap(), "nobody is told\n");
    assert_eq!(git(Path::new(&staged.cwd), &["show", ":src/main.rs"]), "staged");
    for thread in [built, rewound] {
        assert!(!Path::new(&thread.cwd).exists());
    }
    assert_eq!(fs::read_to_string(outside.join("dear.txt")).unwrap(), "mine", "no link is followed");
    let kept = git(&path, &["for-each-ref", "--format=%(objectname)", "refs/boite/kept/"]);
    assert_eq!(kept, lonely, "only the log of the worktree knew it");
    core.stop().await;
}

#[tokio::test]
async fn a_bare_repository_in_what_git_ignores_stays() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".gitignore", "build/\ncache/*/*\n");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "ignore what is built"]);
    let core = Core::start(&folder).await;
    let bare = on_branches(&core, &path, ["whole", "by-its-files"]).await;
    let mirrors = [("build/mirror.git", &bare[0]), ("cache/mirror.git", &bare[1])].map(|(name, thread)| {
        let mirror = Path::new(&thread.cwd).join(name);
        fs::create_dir_all(&mirror).unwrap();
        git(&mirror, &["init", "--bare", "-q"]);
        (thread, mirror)
    });
    for thread in &bare {
        archive(&core, thread.id).await;
    }
    long_ago(&folder);

    for (thread, mirror) in &mirrors {
        let item = weighed(&core, true, &thread.cwd).await;
        assert_eq!(item.action, Action::Keep, "{item:?}");
        assert!(item.reason.contains("holds a git repository"), "{item:?}");
        assert!(git(&path, &["worktree", "list"]).contains(&thread.cwd), "{item:?}");
        assert!(mirror.join("HEAD").exists(), "automatic cleanup deleted {}", mirror.display());
    }
    core.stop().await;
}

/// Somebody else of this computer wrote there, as a build that ran as root does.
#[cfg(unix)]
#[tokio::test]
async fn what_boite_may_not_erase_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".gitignore", "release/\n");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "ignore what is released"]);
    let core = Core::start(&folder).await;
    let [thread] = on_branches(&core, &path, ["released"]).await;
    let release = Path::new(&thread.cwd).join("release");
    write(&release, "image.raw", "an image");
    let set = |mode| fs::set_permissions(&release, fs::Permissions::from_mode(mode)).unwrap();
    set(0o555);
    if host::can_write(&release) {
        // An administrator writes anywhere.
        return core.stop().await;
    }
    archive(&core, thread.id).await;
    long_ago(&folder);

    let item = weighed(&core, true, &thread.cwd).await;
    assert_eq!(item.action, Action::Keep, "{item:?}");
    assert!(item.reason.contains("the removal refused: release/ cannot be erased: "), "{item:?}");
    assert!(release.join("image.raw").exists() && Path::new(&thread.cwd).join(".gitignore").exists());
    set(0o755);
    assert_eq!(weighed(&core, true, &thread.cwd).await.action, Action::Remove);
    core.stop().await;
}

#[tokio::test]
async fn a_file_that_the_repository_lost_stays_in_its_worktree() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let [thread] = &on_branches(&core, &path, ["last"]).await;
    let file = Path::new(&thread.cwd).join("src/main.rs");
    let words = fs::read_to_string(&file).unwrap();
    let object = git(&path, &["rev-parse", "HEAD:src/main.rs"]);
    let object = path.join(".git/objects").join(&object[..2]).join(&object[2..]);
    archive(&core, thread.id).await;
    long_ago(&folder);

    fs::remove_file(&object).unwrap();
    let gone = weighed(&core, true, &thread.cwd).await;
    assert_eq!(gone.action, Action::Keep, "{gone:?}");
    assert!(gone.reason.contains("no longer has src/main.rs"), "{gone:?}");
    // Git only says so of the second one, and ends well.
    let other = git(&path, &["hash-object", "-w", ".git/config"]);
    let other = path.join(".git/objects").join(&other[..2]).join(&other[2..]);
    for held in [vec![], fs::read(other).unwrap()] {
        fs::write(&object, held).unwrap();
        let damaged = weighed(&core, true, &thread.cwd).await;
        assert_eq!(damaged.action, Action::Keep, "{damaged:?}");
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), words);
    core.stop().await;
}

#[tokio::test]
async fn what_a_filter_takes_from_a_file_is_kept() {
    let folder = Folder::new();
    let path = repository(&folder);
    git(&path, &["config", "filter.first.clean", "head -n 1"]);
    git(&path, &["config", "filter.first.smudge", "cat"]);
    write(&path, ".gitattributes", "*.nb filter=first\n");
    write(&path, "run.nb", "words\n");
    write(&path, "same.nb", "words\n");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "notebooks"]);
    let core = Core::start(&folder).await;
    let [thread] = &on_branches(&core, &path, ["ran"]).await;
    write(Path::new(&thread.cwd), "run.nb", "words\nwhat it printed\n");
    git(Path::new(&thread.cwd), &["add", "."]);
    assert_eq!(git(Path::new(&thread.cwd), &["status", "--porcelain"]), "");
    archive(&core, thread.id).await;
    long_ago(&folder);

    let item = weighed(&core, true, &thread.cwd).await;
    assert_eq!(item.action, Action::Remove, "{item:?}");
    let kept = core.call::<worktrees::Recoveries>(api::Empty {}).await;
    let [kept] = &kept[..] else { panic!("{kept:?}") };
    let saved = Path::new(&kept.recovery_path);
    assert_eq!(fs::read_to_string(saved.join("run.nb")).unwrap(), "words\nwhat it printed\n");
    assert_eq!((&kept.path, fs::read_dir(saved).unwrap().count()), (&thread.cwd, 1));
    core.stop().await;
}

#[tokio::test]
async fn an_idle_conversation_gives_its_worktree_up_and_has_it_back() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let [idle, busy, helper, away] = &on_branches(&core, &path, ["idle", "busy", "helper", "away"]).await;
    let kept = commit(&idle.cwd, "kept.txt");
    archive(&core, helper.id).await;
    archive(&core, away.id).await;
    let journal = folder.journal();
    let sql = "UPDATE threads SET data = json_set(data, '$.parentThreadId', ?1) WHERE id = ?2";
    journal.execute(sql, [busy.id.to_string(), helper.id.to_string()]).unwrap();
    let sql = "UPDATE threads SET data = json_set(data, '$.updatedAt', 1) WHERE id = ?1";
    journal.execute(sql, [idle.id.to_string()]).unwrap();
    let own = PathBuf::from(git(Path::new(&idle.cwd), &["rev-parse", "--absolute-git-dir"]));
    let files = ["HEAD", "index", "logs/HEAD"].map(|name| own.join(name));
    for file in files.iter().chain([&Path::new(&idle.cwd).join(".git")]) {
        let long_ago = SystemTime::now() - Duration::from_secs(20 * 24 * 60 * 60);
        fs::File::options().append(true).open(file).unwrap().set_modified(long_ago).unwrap();
    }

    let done = core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await.items;
    let of = |thread: &Thread| done.iter().find(|item| item.path == thread.cwd).unwrap().action;
    assert_eq!(
        [idle, busy, helper, away].map(of),
        [Action::Retire, Action::Keep, Action::Remove, Action::Keep],
        "nobody goes back to the folder of a subagent, so it does not wait: {done:?}"
    );
    assert!(!Path::new(&idle.cwd).exists() && !Path::new(&helper.cwd).exists());
    assert!(core.row(idle.id).await.worktree_removed.is_none());
    assert_eq!(core.turn(idle.id, "back to it").await.status, TurnStatus::Done);
    assert_eq!(head(&idle.cwd), kept);
    core.stop().await;
}

/// Nobody touched it for as many days.
fn untouched(folder: &Path, days: u64) {
    let at = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60 + 60);
    let mut left = vec![folder.to_path_buf()];
    while let Some(path) = left.pop() {
        if path.is_dir() {
            left.extend(fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
        }
        fs::File::open(&path).unwrap().set_modified(at).unwrap();
    }
}

#[tokio::test]
async fn old_folders_in_a_scratch_folder_go_when_nothing_is_at_stake() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let scratch = folder.path().join("scratch");
    let make = |name: &str| -> PathBuf {
        write(&scratch.join(name), "note.txt", name);
        scratch.join(name)
    };
    for name in ["named", "old", "project", ".boite-trash-half"] {
        make(name);
    }
    let own = |name: &str| {
        let own = make(name);
        git(&own, &["init", "-q"]);
        own
    };
    own("changed");
    let unpushed = own("unpushed");
    git(&unpushed, &["add", "."]);
    git(&unpushed, &["commit", "-q", "-m", "only here"]);
    untouched(&scratch, 9);
    make("new");
    // Whoever knows a folder by another name keeps it all the same.
    std::os::unix::fs::symlink(scratch.join("project"), folder.path().join("by another name")).unwrap();
    add_project(&core, &folder.path().join("by another name")).await;
    let cleanup = async |apply: bool| core.ask::<worktrees::Cleanup>(json!({ "apply": apply })).await.items;
    assert!(cleanup(true).await.is_empty(), "nobody named a folder");

    let rules = |folders: Value| {
        json!({ "storageCleanup": { "worktreeKeepWhen": "uncommitted-changes", "worktreeIdleDays": 14,
            "scratchFolders": folders, "scratchAfterDays": 7, "scratchKeep": ["named"] } })
    };
    core.set(rules(json!([scratch, unpushed]))).await;
    for apply in [false, true] {
        let items = cleanup(apply).await;
        let said: Vec<_> = items
            .iter()
            .map(|item| {
                let name = Path::new(&item.path).file_name().unwrap().to_str().unwrap();
                (name, item.action, &*item.reason, item.done)
            })
            .collect();
        let old = "untouched for 7 days or more, no git work and nothing running in it";
        let expected = [
            ("changed", Action::Keep, "uncommitted changes in .", None),
            ("named", Action::Keep, "kept by name (storageCleanup.scratchKeep)", None),
            ("new", Action::Keep, "changed 0 days ago, kept for 7", None),
            ("old", Action::Remove, old, apply.then_some(true)),
            ("project", Action::Keep, "the Boite project by another name is inside it", None),
            ("unpushed", Action::Keep, "commits not pushed in .", None),
        ];
        assert_eq!(said, expected, "a checkout is no scratch folder itself");
        assert_eq!((scratch.join("old").exists(), scratch.join(".boite-trash-half").exists()), (!apply, !apply));
    }
    core.stop().await;
}

/// A folder with nothing but what is elsewhere too goes, and one that somebody is in stays.
#[cfg(unix)]
#[tokio::test]
async fn a_scratch_folder_whose_work_is_elsewhere_too_goes() {
    let folder = Folder::new();
    let origin = repository(&folder);
    let core = Core::start(&folder).await;
    let scratch = folder.path().join("scratch");
    let at = |name: &str| scratch.join(name).to_string_lossy().into_owned();
    for name in ["pushed", "stashed"] {
        git(folder.path(), &["clone", "-q", &origin.to_string_lossy(), &at(name)]);
    }
    write(&scratch.join("stashed"), "src/main.rs", "edited\n");
    git(&scratch.join("stashed"), &["stash", "-q"]);
    git(&origin, &["worktree", "add", "-q", "-b", "side", &at("linked")]);
    git(&origin, &["worktree", "add", "-q", "--detach", &at("detached")]);
    git(&scratch.join("detached"), &["commit", "-q", "--allow-empty", "-m", "only here"]);
    // A repository without files of its own, whose commits the remote has, or nobody else.
    for name in ["bare-pushed.git", "bare-lonely.git"] {
        git(&origin, &["clone", "-q", "--bare", ".", &at(name)]);
    }
    let all = ["fetch", "-q", "origin", "+refs/heads/*:refs/remotes/origin/*"];
    git(&scratch.join("bare-pushed.git"), &all);
    git(folder.path(), &["clone", "-q", &origin.to_string_lossy(), &at("hidden")]);
    git(&scratch.join("hidden"), &["update-index", "--skip-worktree", "src/main.rs"]);
    write(&scratch.join("hidden"), "src/main.rs", "only copy");
    // The one that a test of a repository needs is committed in it, and has no remote of its own.
    git(folder.path(), &["clone", "-q", &origin.to_string_lossy(), &at("fixtures")]);
    let fixtures = scratch.join("fixtures");
    git(&fixtures, &["clone", "-q", "--bare", ".", "tests/repo.git"]);
    git(&fixtures.join("tests/repo.git"), &["update-ref", "refs/heads/loose", "HEAD"]);
    git(&fixtures, &["add", "."]);
    git(&fixtures, &["commit", "-q", "-m", "a repository to test with"]);
    git(&origin, &["fetch", "-q", &at("fixtures"), "HEAD:refs/heads/fixtures"]);
    git(&fixtures, &["fetch", "-q"]);
    write(&scratch.join("busy"), "note.txt", "busy");
    write(&scratch.join("talk"), "note.txt", "talk");
    untouched(&scratch, 9);
    // One of the conversations of a project around them all, by another name.
    let around = add_project(&core, folder.path()).await;
    std::os::unix::fs::symlink(&scratch, folder.path().join("by another name")).unwrap();
    let talk = json!({ "title": "Talk", "cwd": folder.path().join("by another name/talk") });
    let talk = converse(&core, &around, talk).await.unwrap();
    let mut program = std::process::Command::new("sleep").arg("60").current_dir(scratch.join("busy")).spawn().unwrap();

    core.set(json!({ "storageCleanup": { "scratchFolders": [scratch], "scratchAfterDays": 7 } })).await;
    let items = core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await.items;
    program.kill().unwrap();
    program.wait().unwrap();
    let why = |name: &str| {
        let item = items.iter().find(|item| Path::new(&item.path).ends_with(name)).unwrap();
        (item.action == Action::Keep).then_some(&*item.reason)
    };
    assert_eq!((why("pushed"), why("linked"), why("bare-pushed.git")), (None, None, None));
    assert_eq!(why("fixtures"), None);
    assert_eq!(why("bare-lonely.git"), Some("commits not pushed in ."));
    assert_eq!(why("hidden"), Some("changes in . that git was told not to look at (src/main.rs)"));
    assert_eq!(why("stashed"), Some("commits not pushed in ."));
    assert_eq!(why("detached"), Some("a detached head in . with commits no branch has"));
    assert_eq!(why("talk"), Some(&*format!("the conversation \"Talk\" ({}) works in it", talk.id)));
    // Only Linux says where a program works.
    if cfg!(target_os = "linux") {
        assert!(why("busy").unwrap().starts_with("a process works in "));
    }
    assert!(items.iter().all(|item| Path::new(&item.path).exists() == (item.action == Action::Keep)));
    let left = git(&origin, &["worktree", "list", "--porcelain"]);
    assert!(!left.contains("linked") && git(&origin, &["branch", "--list", "side"]).contains("side"), "{left}");
    core.stop().await;
}
