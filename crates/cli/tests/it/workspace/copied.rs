//! Worktrees that are copies of a seed. What they are is what git makes, and they go as any other does.
//!
//! They need a disk that copies folders in one call: where the temporary folder is on another, each test says that it
//! did not run.

use super::{
    add_project, converse,
    worktrees::{archive, long_ago, weighed, worktrees},
};
use crate::core::{Core, Folder, git, repository, script, sh, soon, write};
use api::{
    Time,
    projects::{self, Project},
    threads::{Snooze, SnoozeParams, Thread},
    turns::TurnStatus,
    worktrees::{self, Action},
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};
use tokio::{join, select};

/// Whether folders can be copied in one call there. Says so where they cannot.
fn is_instant(folder: &Folder) -> bool {
    let probe = folder.path().join("probe");
    if let Err(error) = host::subvolume::make(&probe) {
        eprintln!("NOT RUN: no subvolume can be made in {}: {error}", folder.path().display());
        return false;
    }
    fs::remove_dir(probe).unwrap();
    true
}

/// Nobody can erase a seed as it is, and each run would leave one on the disk of whoever tests.
#[test]
fn the_folder_of_a_test_goes_with_the_seed_in_it() {
    let folder = Folder::new();
    if !is_instant(&folder) {
        return;
    }
    let (path, seeds) = (folder.path().to_path_buf(), seeds(&folder.path().join("project")));
    fs::create_dir_all(&seeds).unwrap();
    for name in ["ready", "next"] {
        host::subvolume::make(&seeds.join(name)).unwrap();
        write(&seeds.join(name), "src/main.rs", name);
        host::subvolume::freeze(&seeds.join(name), true).unwrap();
    }
    drop(folder);
    let is_left = path.exists();
    if is_left {
        for name in ["ready", "next"] {
            let _ = host::subvolume::freeze(&seeds.join(name), false);
        }
        fs::remove_dir_all(&path).unwrap();
    }
    assert!(!is_left, "{} stayed", path.display());
}

/// A core that gets its seeds ready at once, with its git as `git` has it: the lines of a script before the real one.
async fn start(folder: &Folder, lines: &str) -> Core {
    let real = host::locate("git").unwrap();
    if !lines.is_empty() {
        script(&folder.path().join("bin/git"), &format!("{lines}\nexec '{}' \"$@\"", sh(&real)));
    }
    let env = [("BOITE_SEED_PACE", "0".into()), ("HERE", sh(folder.path())), ("GIT", sh(&real))];
    Core::start_with(folder, env).await
}

fn seeds(project: &Path) -> PathBuf {
    project.join(".boite/worktrees/.boite-seed")
}

/// The seed is there, and nothing else is on its way.
async fn is_settled(project: &Path) {
    let seeds = seeds(project);
    let is_alone = || fs::read_dir(&seeds).is_ok_and(|all| all.flatten().map(|one| one.file_name()).eq(["ready"]));
    soon("the seed is ready", async || is_alone() && host::subvolume::id(&seeds.join("ready")).is_ok()).await;
}

async fn on(core: &Core, project: &Project, branch: &str) -> Thread {
    converse(core, project, json!({ "worktree": { "branch": branch } })).await.unwrap()
}

/// Makes a worktree by git alone, so that the next one is a copy.
async fn seeded(core: &Core, project: &Project) -> Thread {
    let first = on(core, project, "first").await;
    is_settled(Path::new(&project.path)).await;
    first
}

fn is_copy(thread: &Thread) -> bool {
    host::subvolume::id(Path::new(&thread.cwd)).is_ok()
}

fn store(folder: &Path) -> PathBuf {
    git(folder, &["rev-parse", "--absolute-git-dir"]).into()
}

#[tokio::test]
async fn a_worktree_that_is_a_copy_is_what_git_makes() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, "run.sh", "#!/bin/sh\n");
    host::make_program(&path.join("run.sh")).unwrap();
    host::link_file(Path::new("run.sh"), &path.join("link")).unwrap();
    write(&path, ".gitignore", "node_modules\n.env\n");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "more"]);
    write(&path, ".env", "secret");
    if !is_instant(&folder) {
        return;
    }
    let core = start(&folder, "").await;
    let project = add_project(&core, &path).await;
    let first = seeded(&core, &project).await;
    assert!(!is_copy(&first));

    // The next one starts from a later commit than its seed.
    write(&path, "src/main.rs", "one\n");
    write(&path, "src/new.rs", "new\n");
    git(&path, &["rm", "-q", "old name.txt"]);
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "later"]);
    let second = converse(&core, &project, json!({ "worktree": {} })).await.unwrap();
    let cwd = Path::new(&second.cwd);
    assert!(is_copy(&second), "git made it");
    assert_eq!(git(cwd, &["rev-parse", "HEAD"]), git(&path, &["rev-parse", "HEAD"]));
    assert_eq!(git(cwd, &["branch", "--show-current"]), second.branch.clone().unwrap());
    // Git would read a file again whose time is another one, and this asks for the times alone.
    assert_eq!(git(cwd, &["diff-files"]), "");
    assert_eq!(git(cwd, &["status", "--porcelain", "--ignored"]), "");
    git(cwd, &["fsck", "--no-dangling"]);
    let plain = folder.path().join("plain");
    git(&path, &["worktree", "add", "-q", "--detach", plain.to_str().unwrap()]);
    let all = |folder: &Path| {
        let mut find = Command::new("find");
        find.current_dir(folder).args([".", "-name", ".git", "-prune", "-o", "-printf", "%p %y %m %s %l\\n"]);
        let list = String::from_utf8(find.output().unwrap().stdout).unwrap();
        let mut list: Vec<_> = list.lines().filter(|line| !line.contains(" d ")).map(String::from).collect();
        list.sort();
        list
    };
    assert_eq!(all(cwd), all(&plain));
    assert_eq!(git(cwd, &["ls-files", "--stage"]), git(&plain, &["ls-files", "--stage"]));
    let now = SystemTime::now();
    let age = now.duration_since(fs::metadata(cwd.join("run.sh")).unwrap().modified().unwrap()).unwrap();
    assert!(age.as_secs() < 60, "a build tool takes its files for old ones: {age:?}");
    assert!(!store(cwd).join("locked").exists());
    write(cwd, "src/new.rs", "NEW\n");
    assert_eq!(git(cwd, &["status", "--porcelain"]), "M src/new.rs");
    git(cwd, &["checkout", "-q", "."]);

    let list = git(&path, &["worktree", "list"]);
    assert!(!list.contains("seed"), "{list}");
    let mut list: Vec<_> = worktrees(&core, &project).await.into_iter().map(|one| one.path).collect();
    let mut all = [first.cwd.clone(), second.cwd.clone(), sh(&plain)];
    list.sort();
    all.sort();
    assert_eq!(list, all, "and the seed is none");
    core.stop().await;
}

#[tokio::test]
async fn git_makes_every_worktree_where_it_does_more_than_write_files() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    let core = start(&folder, "").await;
    let project = add_project(&core, &path).await;
    seeded(&core, &project).await;
    let made = async |branch: &str| on(&core, &project, branch).await;
    assert!(is_copy(&made("as-it-is").await));

    let hook = path.join(".git/hooks/post-checkout");
    write(&path, ".git/hooks/post-checkout", "#!/bin/sh\necho ran > hooked\n");
    host::make_program(&hook).unwrap();
    let hooked = made("hooked").await;
    assert_eq!(
        (is_copy(&hooked), fs::read_to_string(Path::new(&hooked.cwd).join("hooked")).unwrap().trim()),
        (false, "ran")
    );
    fs::remove_file(hook).unwrap();

    git(&path, &["config", "core.autocrlf", "true"]);
    let ended = made("ended").await;
    assert_eq!(
        (is_copy(&ended), fs::read_to_string(Path::new(&ended.cwd).join("src/main.rs")).unwrap()),
        (false, "one\r\ntwo\r\n".into())
    );
    git(&path, &["config", "--unset", "core.autocrlf"]);

    git(&path, &["config", "filter.up.smudge", "tr a-z A-Z"]);
    write(&path, ".gitattributes", "*.rs filter=up\n");
    git(&path, &["add", ".gitattributes"]);
    git(&path, &["commit", "-q", "-m", "a filter"]);
    let filtered = made("filtered").await;
    assert_eq!(
        (is_copy(&filtered), fs::read_to_string(Path::new(&filtered.cwd).join("src/main.rs")).unwrap()),
        (false, "ONE\nTWO\n".into())
    );
    soon("a seed that no worktree is made of goes", async || !seeds(&path).join("ready").exists()).await;
    core.stop().await;
}

/// Somebody has the branch at another commit while the folder that comes back with it is copied.
#[tokio::test]
async fn a_worktree_comes_back_at_the_commit_that_its_branch_has_by_then() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    let moves = r#"case "$*" in *--no-checkout*moves*)
[ ! -e "$HERE/to" ] || "$GIT" -C "$HERE/project" update-ref refs/heads/moves "$(cat "$HERE/to")" ;;
esac"#;
    let mut core = start(&folder, moves).await;
    let project = add_project(&core, &path).await;
    seeded(&core, &project).await;
    let thread = on(&core, &project, "moves").await;
    let cwd = Path::new(&thread.cwd);
    let commit = |text: &str| {
        write(cwd, "work.txt", text);
        git(cwd, &["add", "."]);
        git(cwd, &["commit", "-q", "-m", text]);
        git(cwd, &["rev-parse", "HEAD"])
    };
    let (old, new) = (commit("old"), commit("new"));
    fs::remove_dir_all(cwd).unwrap();
    git(&path, &["update-ref", "refs/heads/moves", &old]);
    write(folder.path(), "to", &new);
    assert_eq!(core.turn(thread.id, "hello").await.status, TurnStatus::Done);
    assert_eq!(git(cwd, &["rev-parse", "HEAD"]), new);
    assert_eq!(git(cwd, &["status", "--porcelain"]), "", "its next commit would take back what the branch got");
    assert_eq!(fs::read_to_string(cwd.join("work.txt")).unwrap(), "new");
    core.stop().await;
}

/// Agents clean the folder of a project, and git leaves the seed alone there as it does the worktrees.
#[tokio::test]
async fn git_cleans_a_project_and_says_nothing_of_its_seed() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    let core = start(&folder, "").await;
    let project = add_project(&core, &path).await;
    let first = seeded(&core, &project).await;
    let seed = seeds(&path).join("ready");
    let quiet = |args: &[&str]| {
        let said = Command::new("git").current_dir(&path).args(args).output().unwrap();
        let errors = String::from_utf8_lossy(&said.stderr).into_owned();
        assert!(said.status.success() && !errors.contains("Read-only"), "git {args:?}: {errors}");
        errors
    };
    // One that was made from nothing, and one that followed it.
    for branch in ["second", "third"] {
        assert_eq!(quiet(&["clean", "-fdx"]), "");
        let thread = on(&core, &project, branch).await;
        assert!(is_copy(&thread) && Path::new(&thread.cwd).join(".git").is_file());
        for thread in [&first, &thread] {
            assert_eq!(git(Path::new(&thread.cwd), &["status", "--porcelain", "--ignored"]), "");
        }
        write(&path, "src/main.rs", branch);
        git(&path, &["commit", "-q", "-a", "-m", branch]);
        on(&core, &project, &format!("after-{branch}")).await;
        let head = git(&path, &["rev-parse", "HEAD"]);
        let follows = || fs::read_to_string(seed.join(".git/seed.json")).is_ok_and(|facts| facts.contains(&head));
        soon("the seed follows", async || follows()).await;
        is_settled(&path).await;
    }

    // That took away the file by which git ignores all this, and what comes next works as without a seed.
    assert_eq!(quiet(&["clean", "-fdx"]), "");
    quiet(&["add", "-A"]);
    quiet(&["status"]);
    core.stop().await;
}

/// What is written in a copy while the cleanup empties it stays in the same file: whoever has that open goes on in it.
#[tokio::test]
async fn a_copy_comes_back_when_something_is_written_in_it_as_it_goes() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    // Once git has looked at what changed, it is asked for the names of all files.
    let late = r#"case "$PWD $*" in
*.boite-removing-tracked*ls-files*) [ ! -e "$HERE/late" ] || echo late >> src/main.rs ;;
*.boite-removing-other*ls-files*) [ ! -e "$HERE/late" ] || { mkdir -p notes; echo late > notes/file; } ;;
*.boite-removing-same*ls-files*) [ ! -e "$HERE/late" ] || touch src/main.rs ;;
esac"#;
    let core = start(&folder, late).await;
    let project = add_project(&core, &path).await;
    seeded(&core, &project).await;
    let made = async |branch: &str| {
        let thread = on(&core, &project, branch).await;
        assert!(is_copy(&thread));
        thread
    };
    let (tracked, other, same) = (made("tracked").await, made("other").await, made("same").await);
    let (piped, fuller) = (made("piped").await, made("fuller").await);
    assert!(Command::new("mkfifo").arg(Path::new(&piped.cwd).join("pipe")).status().unwrap().success());
    // A filter of the repository takes something from this one on its way into git.
    git(&path, &["config", "filter.cut.clean", "sed /output/d"]);
    let cwd = Path::new(&fuller.cwd);
    write(cwd, ".gitattributes", "*.nb filter=cut\n");
    write(cwd, "a.nb", "input\noutput\n");
    git(cwd, &["add", "."]);
    git(cwd, &["commit", "-q", "-m", "a notebook"]);
    for thread in [&tracked, &other, &same, &piped, &fuller] {
        archive(&core, thread.id).await;
    }
    write(folder.path(), "late", "");
    long_ago(&folder);
    core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await;
    let at = |thread: &Thread, name: &str| fs::read_to_string(Path::new(&thread.cwd).join(name)).unwrap_or_default();
    assert!(at(&tracked, "src/main.rs").starts_with("one\ntwo\nlate\n"), "it was moved elsewhere");
    assert_eq!(at(&other, "notes/file"), "late\n");
    assert_eq!(at(&same, "src/main.rs"), "one\ntwo\n");
    assert!(!Path::new(&piped.cwd).exists(), "a pipe holds nothing");
    assert!(!Path::new(&fuller.cwd).exists());
    let kept = core.call::<worktrees::Recoveries>(api::Empty {}).await;
    assert_eq!(kept.len(), 1, "only what git has not all of");
    assert_eq!(fs::read_to_string(Path::new(&kept[0].recovery_path).join("a.nb")).unwrap(), "input\noutput\n");

    // One with nothing new goes the next time.
    fs::remove_file(folder.path().join("late")).unwrap();
    core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await;
    assert!([&tracked, &other].iter().all(|thread| Path::new(&thread.cwd).exists()));
    assert!(!Path::new(&same.cwd).exists());
    core.stop().await;
}

/// Most worktrees are no copies, and nothing more is asked about them than before there were any.
#[tokio::test]
async fn git_is_not_asked_twice_about_a_worktree_that_is_no_copy() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = start(&folder, r#"echo "$PWD: $*" >> "$HERE/asked""#).await;
    let project = add_project(&core, &path).await;
    let thread = on(&core, &project, "first").await;
    assert!(!is_copy(&thread));
    archive(&core, thread.id).await;
    let asked = folder.path().join("asked");
    fs::remove_file(&asked).unwrap();
    core.ask::<worktrees::Remove>(json!({ "projectId": project.id, "path": thread.cwd, "force": false })).await;
    let all = fs::read_to_string(asked).unwrap();
    let times = |what: &str| all.lines().filter(|line| line.contains("/first: ") && line.contains(what)).count();
    assert_eq!((times(" status "), times(" ls-files ")), (1, 1), "{all}");
    core.stop().await;
}

#[tokio::test]
async fn no_seed_is_made_where_a_hook_has_git_make_every_worktree() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    git(folder.path(), &["clone", "-q", "project", "plain"]);
    write(&path, ".git/hooks/post-checkout", "#!/bin/sh\n");
    host::make_program(&path.join(".git/hooks/post-checkout")).unwrap();
    let core = start(&folder, "").await;
    let hooked = add_project(&core, &path).await;
    on(&core, &hooked, "first").await;
    // Seeds are made one after another, so the turn of that one is over by then.
    let plain = add_project(&core, &folder.path().join("plain")).await;
    seeded(&core, &plain).await;
    assert!(!seeds(&path).exists());
    core.stop().await;
}

#[tokio::test]
async fn a_copy_that_fails_leaves_nothing_and_git_makes_the_worktree() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    // Git fails once it has the worktree, or finds that somebody else has a folder there.
    let fails = r#"case "$*" in
*--no-checkout*fails*) "$GIT" "$@"; exit 1 ;;
*--no-checkout*theirs*) mkdir -p "$HERE/project/.boite/worktrees/theirs"; echo mine > "$HERE/project/.boite/worktrees/theirs/file" ;;
esac"#;
    let core = start(&folder, fails).await;
    let project = add_project(&core, &path).await;
    seeded(&core, &project).await;
    let is_whole = |thread: &Thread| {
        let cwd = Path::new(&thread.cwd);
        assert!(!is_copy(thread) && !store(cwd).join("locked").exists());
        assert_eq!(fs::read_to_string(cwd.join("src/main.rs")).unwrap(), "one\ntwo\n");
        assert_eq!(git(cwd, &["status", "--porcelain", "--ignored"]), "");
        assert_eq!(git(cwd, &["branch", "--show-current"]), thread.branch.clone().unwrap());
    };
    is_whole(&on(&core, &project, "fails").await);
    is_settled(&path).await;

    let refused = converse(&core, &project, json!({ "worktree": { "branch": "theirs" } })).await.unwrap_err();
    assert!(refused.message.contains("already exists"), "{}", refused.message);
    assert_eq!(fs::read_to_string(path.join(".boite/worktrees/theirs/file")).unwrap(), "mine\n");

    assert_eq!(git(&path, &["worktree", "list"]).lines().count(), 3);

    // A seed whose files are not all as git wrote them is none, as after a power cut, and makes room for one that is.
    // So does one that came here with a copy of its project.
    let ready = seeds(&path).join("ready");
    let file = ready.join("src/main.rs");
    for branch in ["lacks", "emptied", "rewritten", "plain"] {
        host::subvolume::freeze(&ready, false).unwrap();
        match branch {
            "lacks" => fs::remove_file(&file).unwrap(),
            "emptied" => fs::write(&file, "").unwrap(),
            "rewritten" => fs::write(&file, "two\none\n").unwrap(),
            _ => {
                let old = folder.path().join("old");
                fs::rename(&ready, &old).unwrap();
                assert!(Command::new("cp").arg("-a").args([&old, &ready]).status().unwrap().success());
            }
        }
        is_whole(&on(&core, &project, branch).await);
        is_settled(&path).await;
        let next = on(&core, &project, &format!("after-{branch}")).await;
        assert!(is_copy(&next), "the seed stays as it is: {branch}");
        assert_eq!(git(Path::new(&next.cwd), &["status", "--porcelain"]), "");
    }
    core.stop().await;
}

/// A core is killed when git knows the worktree, before the copy has its place or right after.
#[tokio::test]
async fn nothing_is_left_of_a_copy_whose_core_was_killed() {
    for has_its_place in [false, true] {
        let folder = Folder::new();
        let path = repository(&folder);
        if !is_instant(&folder) {
            return;
        }
        let held = folder.path().join("held");
        let waits = r#"case "$*" in *--no-checkout*)
"$GIT" "$@"; code=$?
while [ -e "$HERE/held" ]; do : > "$HERE/reached"; sleep 0.02; done
exit $code ;;
esac"#;
        let core = start(&folder, waits).await;
        let project = add_project(&core, &path).await;
        seeded(&core, &project).await;
        fs::write(&held, "").unwrap();
        let reached = soon("git has made it", async || folder.path().join("reached").exists());
        select! {
            _ = on(&core, &project, "second") => panic!("nobody has it yet"),
            () = reached => {}
        }
        core.crash().await;
        fs::remove_file(&held).unwrap();
        let cwd = path.join(".boite/worktrees/second");
        let store = store(&cwd);
        assert_eq!(fs::read_to_string(store.join("locked")).unwrap().trim(), "initializing");
        let left: Vec<_> = fs::read_dir(seeds(&path)).unwrap().flatten().map(|one| one.path()).collect();
        let copy = left.iter().find(|one| !one.ends_with("ready")).unwrap();
        if has_its_place {
            fs::remove_dir_all(copy.join(".git")).unwrap();
            fs::copy(cwd.join(".git"), copy.join(".git")).unwrap();
            host::subvolume::exchange(copy, &cwd).unwrap();
            assert!(cwd.join("src/main.rs").exists());
        }

        let core = start(&folder, waits).await;
        let is_gone = || !cwd.exists() && !store.exists() && git(&path, &["branch", "--list", "second"]).is_empty();
        soon("the next core takes it away", async || is_gone()).await;
        assert_eq!(git(&path, &["worktree", "list"]).lines().count(), 2);
        // What lies there for an hour belongs to nobody.
        fs::rename(copy, copy.with_file_name("new-1-left")).unwrap();
        let second = on(&core, &project, "second").await;
        assert!(is_copy(&second));
        is_settled(&path).await;

        // The same for one that comes back to a conversation, which has its branch already.
        write(&cwd, "work.txt", "committed");
        git(&cwd, &["add", "."]);
        git(&cwd, &["commit", "-q", "-m", "work"]);
        fs::remove_dir_all(&cwd).unwrap();
        fs::write(&held, "").unwrap();
        fs::remove_file(folder.path().join("reached")).unwrap();
        let reached = soon("git has made it again", async || folder.path().join("reached").exists());
        select! {
            _ = core.prompt(second.id, "hello") => panic!("its folder is not there"),
            () = reached => {}
        }
        core.crash().await;
        fs::remove_file(&held).unwrap();
        let mut core = start(&folder, waits).await;
        assert_eq!(core.turn(second.id, "again").await.status, TurnStatus::Done);
        assert_eq!(fs::read_to_string(cwd.join("work.txt")).unwrap(), "committed");
        assert!(!store.join("locked").exists());
        assert_eq!(git(&cwd, &["status", "--porcelain"]), "");
        core.stop().await;
    }
}

#[tokio::test]
async fn copies_are_whole_while_their_seed_gets_another_commit() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    for n in 0..300 {
        write(&path, &format!("many/{}/{n}.txt", n % 20), format!("{n}\n"));
    }
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "many"]);
    let core = start(&folder, "").await;
    let project = add_project(&core, &path).await;
    seeded(&core, &project).await;
    let mut copies = 0;
    for round in 0..8 {
        for n in (round..300).step_by(7) {
            write(&path, &format!("many/{}/{n}.txt", n % 20), format!("{n} in {round}\n"));
        }
        fs::remove_file(path.join(format!("many/{}/{}.txt", round * 20 % 20, round * 20))).unwrap();
        git(&path, &["add", "."]);
        git(&path, &["commit", "-q", "-m", "next"]);
        // The first of them has the seed follow while the others are copied.
        let made = async |name: &str| on(&core, &project, &format!("{name}-{round}")).await;
        let (one, two, three, four) = join!(made("one"), made("two"), made("three"), made("four"));
        for thread in [one, two, three, four] {
            copies += usize::from(is_copy(&thread));
            let cwd = Path::new(&thread.cwd);
            assert_eq!(git(cwd, &["rev-parse", "HEAD"]), git(&path, &["rev-parse", "HEAD"]));
            assert_eq!(git(cwd, &["status", "--porcelain", "--ignored"]), "");
            // It reads every file again without this.
            fs::remove_file(store(cwd).join("index")).unwrap();
            git(cwd, &["reset", "-q"]);
            assert_eq!(git(cwd, &["status", "--porcelain", "--ignored"]), "");
        }
    }
    assert!(copies > 16, "{copies} of 32 are copies");
    is_settled(&path).await;
    git(&path, &["fsck", "--no-dangling"]);
    core.stop().await;
}

#[tokio::test]
async fn a_copy_goes_as_any_worktree_and_what_came_late_is_kept() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".gitignore", "built\n");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "ignore"]);
    if !is_instant(&folder) {
        return;
    }
    let core = start(&folder, "").await;
    let project = add_project(&core, &path).await;
    seeded(&core, &project).await;
    let made = async |branch: &str| {
        let thread = on(&core, &project, branch).await;
        assert!(is_copy(&thread));
        archive(&core, thread.id).await;
        thread
    };
    let removal = |thread: &Thread, force| json!({ "projectId": project.id, "path": thread.cwd, "force": force });
    let by_hand = made("by-hand").await;
    core.ask::<worktrees::Remove>(removal(&by_hand, false)).await;
    assert!(!Path::new(&by_hand.cwd).exists());

    let (over, dirty, ahead) = (made("over").await, made("dirty").await, made("ahead").await);
    write(Path::new(&over.cwd), "built/deep/file", "a tool makes it again");
    write(Path::new(&dirty.cwd), "work.txt", "nowhere else");
    write(Path::new(&ahead.cwd), "work.txt", "committed");
    git(Path::new(&ahead.cwd), &["add", "."]);
    git(Path::new(&ahead.cwd), &["commit", "-q", "-m", "on no other branch"]);
    core.refused::<worktrees::Remove>(removal(&ahead, false)).await;
    long_ago(&folder);
    let weighed = async |thread: &Thread| weighed(&core, false, &thread.cwd).await.action;
    let found = (weighed(&over).await, weighed(&dirty).await, weighed(&ahead).await);
    assert_eq!(found, (Action::Remove, Action::Keep, Action::Retire));
    core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await;
    assert!(!Path::new(&over.cwd).exists() && !Path::new(&ahead.cwd).exists());
    assert_eq!(git(&path, &["show", "ahead:work.txt"]), "committed");
    assert_eq!(fs::read_to_string(Path::new(&dirty.cwd).join("work.txt")).unwrap(), "nowhere else");
    write(Path::new(&dirty.cwd), "more.txt", "it can still be written in");

    core.refused::<worktrees::Remove>(removal(&dirty, false)).await;
    core.ask::<worktrees::Remove>(removal(&dirty, true)).await;
    assert!(!Path::new(&dirty.cwd).exists());
    let kept = core.call::<worktrees::Recoveries>(api::Empty {}).await;
    assert_eq!(git(&path, &["show", &format!("{}:work.txt", kept[0].recovery_path)]), "nowhere else");
    assert_eq!(git(&path, &["worktree", "list"]).lines().count(), 2, "the project and the first");

    assert!(seeds(&path).join("ready").is_dir());
    core.ask::<projects::Remove>(json!({ "projectId": project.id })).await;
    soon("the seed goes with its project", async || !seeds(&path).exists()).await;
    core.stop().await;
}

/// The one call that removes a copy takes nothing with it that somebody else put there, nor what a link leads to.
#[tokio::test]
async fn what_others_have_in_a_copy_is_judged_as_in_any_worktree() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".gitignore", "built\n");
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "ignore"]);
    if !is_instant(&folder) {
        return;
    }
    let core = start(&folder, "").await;
    let project = add_project(&core, &path).await;
    seeded(&core, &project).await;
    let outside = folder.path().join("outside");
    write(&outside, "keep.txt", "not ours");
    let made = async |branch: &str, theirs: &str| {
        let thread = on(&core, &project, branch).await;
        assert!(is_copy(&thread));
        let cwd = Path::new(&thread.cwd);
        fs::create_dir(cwd.join("built")).unwrap();
        host::link_folder(&outside, &cwd.join("built/link")).unwrap();
        host::subvolume::make(&cwd.join(theirs)).unwrap();
        write(&cwd.join(theirs), "file", "in a subvolume of its own");
        archive(&core, thread.id).await;
        thread
    };
    let removal = |thread: &Thread, force| json!({ "projectId": project.id, "path": thread.cwd, "force": force });

    // Git ignores it, and it goes as all that git ignores.
    let (ignored, by_hand) = (made("ignored", "built/theirs").await, made("by-hand", "built/theirs").await);
    core.ask::<worktrees::Remove>(removal(&by_hand, false)).await;
    // A repository in it stays, whoever asks.
    let holds = made("holds", "built/theirs").await;
    git(&Path::new(&holds.cwd).join("built/theirs"), &["init", "-q"]);
    core.refused::<worktrees::Remove>(removal(&holds, true)).await;
    // Git shows it.
    let shown = made("shown", "theirs").await;
    core.refused::<worktrees::Remove>(removal(&shown, false)).await;
    long_ago(&folder);
    core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await;
    let is_there = |thread: &Thread| Path::new(&thread.cwd).exists();
    assert_eq!([&ignored, &by_hand, &holds, &shown].map(is_there), [false, false, true, true]);
    assert!(Path::new(&holds.cwd).join("built/theirs/.git").exists());
    assert!(Path::new(&shown.cwd).join("theirs/file").exists());
    core.ask::<worktrees::Remove>(removal(&shown, true)).await;
    let kept = core.call::<worktrees::Recoveries>(api::Empty {}).await;
    let file = format!("{}:theirs/file", kept[0].recovery_path);
    assert_eq!(git(&path, &["show", &file]), "in a subvolume of its own");
    assert_eq!(fs::read_to_string(outside.join("keep.txt")).unwrap(), "not ours");
    core.stop().await;
}

/// A project can be known by a link, and git names its worktrees by the folder that this leads to.
#[tokio::test]
async fn a_seed_stays_until_no_worktree_was_made_of_it_for_long() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    let (link, unused) = (folder.path().join("link"), folder.path().join("unused"));
    host::link_folder(&path, &link).unwrap();
    git(folder.path(), &["clone", "-q", "project", "unused"]);
    let core = start(&folder, "").await;
    let (used, project) = (add_project(&core, &link).await, add_project(&core, &unused).await);
    assert_eq!(Path::new(&used.path), link);
    let thread = seeded(&core, &used).await;
    seeded(&core, &project).await;
    core.stop().await;
    let id = || host::subvolume::id(&seeds(&link).join("ready")).unwrap();
    let before = id();
    fs::File::open(seeds(&unused)).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();

    let core = start(&folder, "").await;
    // The core looks when its timer says so, and reads the timers again when one is set.
    folder.journal().execute("UPDATE timers SET at = 0 WHERE what LIKE '%Cleanup%'", []).unwrap();
    let until = Some(Time::now() + Duration::from_secs(3600));
    core.call::<Snooze>(SnoozeParams { thread_id: thread.id, until }).await;
    soon("the one that nobody used goes", async || !seeds(&unused).exists()).await;
    // Another one is made once the core has looked at them all.
    on(&core, &project, "second").await;
    is_settled(&unused).await;
    assert_eq!(id(), before);
    core.stop().await;
}

/// The seed of a worktree that is a project as well is no repository that somebody has in there.
#[tokio::test]
async fn a_worktree_that_is_a_project_goes_with_its_seed() {
    let folder = Folder::new();
    let path = repository(&folder);
    if !is_instant(&folder) {
        return;
    }
    let core = start(&folder, "").await;
    let project = add_project(&core, &path).await;
    let removal =
        |project: &Project, thread: &Thread| json!({ "projectId": project.id, "path": thread.cwd, "force": false });
    let made = async |branch: &str| {
        let thread = on(&core, &project, branch).await;
        let own = add_project(&core, Path::new(&thread.cwd)).await;
        let inner = seeded(&core, &own).await;
        for thread in [&thread, &inner] {
            archive(&core, thread.id).await;
        }
        core.ask::<worktrees::Remove>(removal(&own, &inner)).await;
        assert!(seeds(Path::new(&thread.cwd)).join("ready").exists());
        thread
    };
    let (by_hand, cleaned) = (made("by-hand").await, made("cleaned").await);
    core.ask::<worktrees::Remove>(removal(&project, &by_hand)).await;
    assert!(!Path::new(&by_hand.cwd).exists());
    long_ago(&folder);
    core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await;
    assert!(!Path::new(&cleaned.cwd).exists());
    core.stop().await;
}

/// A core ended as it emptied a worktree, and a program that was still there wrote in it.
#[tokio::test]
async fn a_worktree_that_was_half_empty_comes_back_whole() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = start(&folder, "").await;
    let project = add_project(&core, &path).await;
    let thread = on(&core, &project, "cut").await;
    core.stop().await;
    let cwd = Path::new(&thread.cwd);
    let aside = cwd.with_file_name(".boite-removing-cut");
    fs::create_dir(&aside).unwrap();
    let aside = aside.join("checkout");
    git(&path, &["worktree", "move", cwd.to_str().unwrap(), aside.to_str().unwrap()]);
    fs::remove_file(aside.join("src/main.rs")).unwrap();
    write(&aside, "notes/file", "late");

    let core = start(&folder, "").await;
    core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await;
    assert_eq!(git(cwd, &["status", "--porcelain"]), "?? notes/");
    assert_eq!(fs::read_to_string(cwd.join("src/main.rs")).unwrap(), "one\ntwo\n");
    core.stop().await;
}
