//! What each turn changed, and files that go back with the messages.

use super::{add_project, converse};
use crate::{
    attachments::emptied,
    core::{Core, Folder, git, repository, script, sh, soon, write},
};
use api::{
    ThreadId,
    branches::{self, FilesStatus},
    messages::Role,
    questions, threads,
    turns::{self, Turn, TurnStatus},
};
use serde_json::json;
use std::{
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

#[tokio::test]
async fn what_a_turn_changed_is_kept_apart_from_what_the_person_does() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    write(&path, "src/main.rs", "the person's\n");
    git(&path, &["add", "."]);
    let before = (git(&path, &["status", "--porcelain"]), git(&path, &["ls-files", "--stage"]));

    let turn = work(&mut core, thread.id, || write(&path, "made.txt", "by the agent")).await;
    // The next one waits for what the first one left.
    core.turn(thread.id, "more").await;

    let trees = "SELECT data ->> '$.before.tree', data ->> '$.after.tree' FROM checkpoints WHERE id = ?1";
    let (from, to): (String, String) =
        folder.journal().query_row(trees, [turn.id.to_string()], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    assert_eq!(git(&path, &["diff-tree", "-r", "--name-status", &from, &to]), "A\tmade.txt");
    assert_eq!(git(&path, &["show", &format!("{from}:src/main.rs")]), "the person's");
    fs::remove_file(path.join("made.txt")).unwrap();
    assert_eq!((git(&path, &["status", "--porcelain"]), git(&path, &["ls-files", "--stage"])), before);
    assert_eq!(git(&path, &["log", "--all", "--format=%s"]), "first");
    core.stop().await;
}

/// A turn whose agent does `something` to the files.
async fn work(core: &mut Core, thread: ThreadId, something: impl FnOnce()) -> Turn {
    let turn = core.prompt(thread, "/ask go on?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    something();
    let answer = json!({ "threadId": thread, "questionId": asked.id, "optionIds": [], "text": "yes" });
    core.ask::<questions::Answer>(answer).await;
    core.finished(turn.id).await
}

/// Nobody waits for the copy of the files. A core that is killed before it is made has the next one make it, and what
/// the person wrote meanwhile stays.
#[cfg(unix)]
#[tokio::test]
async fn a_turn_is_over_before_its_files_are_noted() {
    let folder = Folder::new();
    let (path, held) = (repository(&folder), folder.path().join("held"));
    let real = host::locate("git").unwrap();
    let slow = "case \"$*\" in *write-tree*) while [ -e \"$HELD\" ]; do sleep 0.02; done ;; esac";
    script(&folder.path().join("bin/git"), &format!("{slow}\nexec '{}' \"$@\"", sh(&real)));
    let env = || [("HELD", sh(&held))];
    let mut core = Core::start_with(&folder, env()).await;
    let id = core.thread(&folder).await.id;
    let turn = work(&mut core, id, || {
        write(&path, "made.txt", "by the agent");
        fs::write(&held, "").unwrap();
    })
    .await;
    assert!(core.said_by(Role::Assistant, id).await.len() == 1);
    core.crash().await;

    let over = UNIX_EPOCH + Duration::from_millis(turn.finished_at.unwrap().0 as u64);
    let is_since = || {
        write(&path, "mine.txt", "mine");
        fs::metadata(path.join("mine.txt")).unwrap().modified().unwrap() > over + Duration::from_millis(1)
    };
    soon("the clock goes on", async || is_since()).await;
    // One that is moved there keeps the time it was written at.
    write(&path, "old.txt", "mine too");
    fs::File::options().append(true).open(path.join("old.txt")).unwrap().set_modified(UNIX_EPOCH).unwrap();
    fs::remove_file(&held).unwrap();
    let core = Core::start_with(&folder, env()).await;
    let back = core.rewind(id, core.said_by(Role::User, id).await[0]).await.files.unwrap();
    let mut refused = back.git.unwrap().refused_paths;
    refused.sort();
    assert_eq!(
        (back.status, back.count, refused),
        (FilesStatus::Restored, 1, vec!["mine.txt".into(), "old.txt".into()])
    );
    assert!(!path.join("made.txt").exists() && path.join("mine.txt").exists() && path.join("old.txt").exists());
    core.stop().await;
}

/// What a turn starts from has its own time to be copied in, however long the copy after the last turn takes.
#[cfg(unix)]
#[tokio::test]
async fn a_slow_copy_costs_the_next_turn_none_of_its_own() {
    let folder = Folder::new();
    let (path, slow) = (repository(&folder), folder.path().join("slow"));
    let real = host::locate("git").unwrap();
    let waits = "case \"$*\" in *write-tree*) [ -e \"$SLOW\" ] && sleep 4 ;; esac";
    script(&folder.path().join("bin/git"), &format!("{waits}\nexec '{}' \"$@\"", sh(&real)));
    let mut core = Core::start_with(&folder, [("SLOW", sh(&slow))]).await;
    let id = core.thread(&folder).await.id;
    work(&mut core, id, || {
        write(&path, "one.txt", "one");
        fs::write(&slow, "").unwrap();
    })
    .await;
    work(&mut core, id, || {
        fs::remove_file(&slow).unwrap();
        write(&path, "two.txt", "two");
    })
    .await;
    let back = core.rewind(id, core.said_by(Role::User, id).await[1]).await.files.unwrap();
    assert_eq!((back.status, back.count), (FilesStatus::Restored, 1));
    assert!(path.join("one.txt").exists() && !path.join("two.txt").exists());
    core.stop().await;
}

/// Two projects of one repository, whose copies are made one at a time.
#[cfg(unix)]
async fn neighbours(core: &Core, path: &Path) -> [ThreadId; 2] {
    let one = async |name: &str| {
        write(path, &format!("{name}/first.txt"), "first");
        converse(core, &add_project(core, &path.join(name)).await, json!({})).await.unwrap().id
    };
    [one("a").await, one("b").await]
}

/// How long a neighbour of the same repository is at it says nothing of a folder.
#[cfg(unix)]
#[tokio::test]
async fn a_slow_neighbour_costs_a_turn_none_of_its_own_time() {
    let folder = Folder::new();
    let (path, slow) = (repository(&folder), folder.path().join("slow"));
    let real = host::locate("git").unwrap();
    let waits = "case \"$*\" in *write-tree*) [ -e \"$SLOW\" ] && sleep 4 ;; esac";
    script(&folder.path().join("bin/git"), &format!("{waits}\nexec '{}' \"$@\"", sh(&real)));
    let mut core = Core::start_with(&folder, [("SLOW", sh(&slow))]).await;
    let [one, other] = neighbours(&core, &path).await;
    work(&mut core, one, || {
        write(&path, "a/one.txt", "one");
        fs::write(&slow, "").unwrap();
    })
    .await;
    work(&mut core, other, || {
        fs::remove_file(&slow).unwrap();
        write(&path, "b/two.txt", "two");
    })
    .await;
    let back = core.rewind(other, core.said_by(Role::User, other).await[0]).await.files.unwrap();
    assert_eq!((back.status, back.count), (FilesStatus::Restored, 1));
    assert!(path.join("a/one.txt").exists() && !path.join("b/two.txt").exists());
    core.stop().await;
}

/// A prompt leaves without a copy when those before it take too long, and the next one has its own again.
#[cfg(unix)]
#[tokio::test]
async fn copies_that_hang_hold_a_prompt_for_no_longer_than_one_does() {
    let folder = Folder::new();
    let (path, held) = (repository(&folder), folder.path().join("held"));
    let real = host::locate("git").unwrap();
    let hangs = "case \"$*\" in *write-tree*) while [ -e \"$HELD\" ]; do sleep 0.02; done ;; esac";
    script(&folder.path().join("bin/git"), &format!("{hangs}\nexec '{}' \"$@\"", sh(&real)));
    let mut core = Core::start_with(&folder, [("HELD", sh(&held))]).await;
    let above = core.thread(&folder).await.id;
    let [one, other] = neighbours(&core, &path).await;
    let turns = [core.prompt(one, "/ask go on?").await, core.prompt(other, "/ask go on?").await];
    let mut questions = vec![];
    for _ in &turns {
        questions.push(core.hear::<questions::Asked>(|_| true).await.0);
    }
    fs::write(&held, "").unwrap();
    for asked in questions {
        let answer = json!({ "threadId": asked.thread_id, "questionId": asked.id, "optionIds": [], "text": "yes" });
        core.ask::<questions::Answer>(answer).await;
    }
    for _ in turns {
        core.hear::<turns::Finished>(|_| true).await;
    }
    work(&mut core, above, || fs::remove_file(&held).unwrap()).await;
    work(&mut core, above, || write(&path, "made.txt", "by the agent")).await;
    let back = core.rewind(above, core.said_by(Role::User, above).await[1]).await.files.unwrap();
    assert_eq!((back.status, back.count), (FilesStatus::Restored, 1));
    assert!(!path.join("made.txt").exists());
    core.stop().await;
}

#[tokio::test]
async fn files_go_back_and_forth_with_the_messages() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let read = |name: &str| fs::read_to_string(path.join(name)).ok();
    let state = || (read("made.txt"), read("src/main.rs"));
    let left = || (Some("by the agent".into()), Some("edited twice".into()));

    work(&mut core, id, || write(&path, "src/main.rs", "edited")).await;
    work(&mut core, id, || {
        write(&path, "src/main.rs", "edited twice");
        write(&path, "made.txt", "by the agent");
    })
    .await;
    let prompts = core.said_by(Role::User, id).await;
    let back = core.rewind(id, prompts[1]).await.files.unwrap();
    assert_eq!((back.status, back.count, state()), (FilesStatus::Restored, 2, (None, Some("edited".into()))));
    let point = json!({ "threadId": id, "messageId": prompts[1] });
    let forth = core.ask::<branches::Unrewind>(point.clone()).await;
    assert_eq!((forth.files.count, state()), (2, left()));

    // What the person did since is never lost: then all of it stays as it is.
    core.rewind(id, prompts[1]).await;
    write(&path, "made.txt", "mine");
    let problem = core.refused::<branches::Unrewind>(point.clone()).await;
    assert!(problem.message.starts_with("made.txt changed"), "{}", problem.message);
    assert_eq!((core.messages(id).await.len(), read("src/main.rs").as_deref()), (2, Some("edited")));
    fs::remove_file(path.join("made.txt")).unwrap();
    assert_eq!((core.ask::<branches::Unrewind>(point).await.files.count, state()), (2, left()));

    // Going back is refused for the same.
    write(&path, "made.txt", "mine");
    let point = json!({ "threadId": id, "messageId": prompts[0] });
    let refused = core.refused::<branches::Rewind>(point).await.data.unwrap();
    assert_eq!((&refused["reason"], &refused["path"]), (&json!("file-conflict"), &json!("made.txt")));
    assert_eq!((core.messages(id).await.len(), read("src/main.rs").as_deref()), (4, Some("edited twice")));
    core.stop().await;
}

/// Git for Windows ends every line with `\r\n` as it writes a file, and most agents end theirs with `\n`.
#[tokio::test]
async fn files_go_back_with_the_line_endings_they_had() {
    let folder = Folder::new();
    let path = repository(&folder);
    // The second has git refuse a file whose endings it would not give back.
    for name in ["core.autocrlf", "core.safecrlf"] {
        git(&path, &["config", name, "true"]);
    }
    let files = ["by the agent.txt", "by git.txt", "not committed.txt"];
    let write = |texts: [&str; 3]| files.iter().zip(texts).for_each(|(name, text)| write(&path, name, text));
    let read = || files.map(|name| fs::read_to_string(path.join(name)).unwrap());
    write(["one\ntwo\n", "one\r\ntwo\r\n", "one\r\ntwo\r\n"]);
    git(&path, &["-c", "core.safecrlf=false", "add", "."]);
    git(&path, &["commit", "-q", "-m", "work"]);
    let before = ["one\ntwo\n", "one\r\ntwo\r\n", "one\n2\n"];
    write(before);

    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let after = ["one\ntwo\nthree\n", "one\ntwo\n3\n", "one\r\n2\r\n3\r\n"];
    work(&mut core, id, || write(after)).await;
    let prompt = core.said_by(Role::User, id).await[0];
    let point = json!({ "threadId": id, "messageId": prompt });
    for _ in 0..2 {
        let back = core.rewind(id, prompt).await.files.unwrap();
        assert_eq!((back.status, back.count), (FilesStatus::Restored, 3), "{:?}", back.reason);
        assert_eq!(read(), before);
        assert_eq!(core.ask::<branches::Unrewind>(point.clone()).await.files.count, 3);
        assert_eq!(read(), after);
    }
    core.stop().await;
}

#[tokio::test]
async fn a_folder_outside_git_goes_back_too() {
    let folder = Folder::new();
    let (path, copies) = (folder.path().join("project"), folder.data().join("copies"));
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    write(&path, "letter.txt", "mine\r\n");
    work(&mut core, id, || write(&path, "letter.txt", "by the agent")).await;
    let prompt = core.said_by(Role::User, id).await[0];
    let back = core.rewind(id, prompt).await.files.unwrap();
    let letter = fs::read_to_string(path.join("letter.txt")).unwrap();
    assert_eq!((back.status, back.count, &*letter), (FilesStatus::Restored, 1, "mine\r\n"), "{:?}", back.reason);
    assert!(!path.join(".git").exists());
    assert_eq!(fs::read_dir(&copies).unwrap().count(), 1);

    // The copies go with the last conversation that needed them.
    core.ask::<threads::Remove>(json!({ "threadId": id })).await;
    core.stop().await;
    folder.journal().execute_batch("UPDATE trash SET at = 0; UPDATE timers SET at = 0").unwrap();
    let core = Core::start(&folder).await;
    emptied(&copies).await;
    core.stop().await;
}

#[tokio::test]
async fn an_incognito_folder_goes_back_and_leaves_nothing() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.incognito("echo").await;
    let path = Path::new(&thread.cwd);
    work(&mut core, thread.id, || write(path, "letter.txt", "by the agent")).await;
    let prompt = core.said_by(Role::User, thread.id).await[0];
    let back = core.rewind(thread.id, prompt).await.files.unwrap();
    assert_eq!((back.status, back.count), (FilesStatus::Restored, 1), "{:?}", back.reason);
    assert!(!path.join("letter.txt").exists());
    core.ask::<threads::Remove>(json!({ "threadId": thread.id })).await;
    emptied(&folder.data().join("incognito/copies")).await;
    assert!(!folder.data().join("copies").exists());
    core.stop().await;
}

#[tokio::test]
async fn a_folder_around_the_core_has_no_copy() {
    let folder = Folder::new();
    // Whether it is in a repository or in none.
    around(&folder).await;
    let folder = Folder::new();
    git(folder.path(), &["init", "--quiet"]);
    around(&folder).await;
}

async fn around(folder: &Folder) {
    let mut core = Core::start(folder).await;
    let project = add_project(&core, folder.path()).await;
    let id = converse(&core, &project, json!({})).await.unwrap().id;
    work(&mut core, id, || write(folder.path(), "letter.txt", "by the agent")).await;
    let prompt = core.said_by(Role::User, id).await[0];
    let back = core.rewind(id, prompt).await.files.unwrap();
    assert_eq!(back.status, FilesStatus::Unavailable, "the journal would go back too");
    assert!(back.reason.unwrap().contains("holds too much"));
    assert!(!folder.data().join("copies").exists());
    core.stop().await;
}

#[tokio::test]
async fn a_folder_around_a_repository_shares_its_files() {
    let folder = Folder::new();
    let path = repository(&folder);
    let around = path.parent().unwrap().join("around");
    fs::create_dir(&around).unwrap();
    fs::rename(&path, around.join("project")).unwrap();
    let mut core = Core::start(&folder).await;
    let mut ids = vec![];
    for path in [&around, &around.join("project")] {
        let project = add_project(&core, path).await;
        ids.push(converse(&core, &project, json!({})).await.unwrap().id);
    }
    let turn = core.prompt(ids[0], "/ask go on?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    core.turn(ids[1], "hello").await;
    let answer = json!({ "threadId": ids[0], "questionId": asked.id, "optionIds": [], "text": "yes" });
    core.ask::<questions::Answer>(answer).await;
    core.finished(turn.id).await;
    for id in ids {
        let prompt = core.said_by(Role::User, id).await[0];
        let back = core.rewind(id, prompt).await.files.unwrap();
        assert_eq!(back.reason.as_deref(), Some("Two turns ran concurrently in this folder."));
    }
    core.stop().await;
}

#[tokio::test]
async fn a_fork_has_a_worktree_that_starts_where_its_source_is() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let source = converse(&core, &project, json!({ "worktree": { "branch": "one" } })).await.unwrap();
    core.turn(source.id, "hello").await;
    // Its branch gets a name meanwhile, and nobody can commit to it then.
    let named = "SELECT NOT data ->> '$.branchNamingPending' FROM threads WHERE id = ?1";
    let named = async || folder.journal().query_row(named, [source.id], |row| row.get(0)).unwrap();
    soon("its branch has a name", named).await;
    write(Path::new(&source.cwd), "work.txt", "committed");
    git(Path::new(&source.cwd), &["add", "."]);
    git(Path::new(&source.cwd), &["commit", "-q", "-m", "work"]);

    let last = core.said_by(Role::Assistant, source.id).await[0];
    let point = json!({ "threadId": source.id, "messageId": last, "worktree": true });
    let fork = core.ask::<branches::Fork>(point).await.read().unwrap();
    assert!(fork.title.ends_with(" (fork)"), "{}", fork.title);
    assert_eq!(fork.fork_origin.unwrap().mode, branches::Memory::Seeded);
    assert!(fork.cwd != source.cwd && fork.branch != source.branch);
    assert_eq!(fs::read_to_string(Path::new(&fork.cwd).join("work.txt")).unwrap(), "committed");
    assert_eq!(core.turn(fork.id, "and here?").await.status, TurnStatus::Done);
    assert!(core.last_words(fork.id).await.contains("User: hello\n"), "a new agent is told what was said");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_is_ready_still_waits_for_the_copy_of_the_files() {
    let folder = Folder::new();
    let path = repository(&folder);
    // Git takes a second to find what changed while such a file is there.
    let git = sh(&host::locate("git").unwrap());
    let slow = format!("[ ! -e a.slow ] || case \"$*\" in *--modified*) sleep 1;; esac\nexec '{git}' \"$@\"");
    script(&folder.path().join("bin/git"), &slow);
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.turn(thread.id, "hello").await;

    write(&path, "a.slow", "text");
    let turn = core.turn(thread.id, "and now").await;
    let took = turn.finished_at.unwrap().0 - turn.started_at.unwrap().0;
    assert!(took >= 700, "it was given its prompt after {took} ms at most");

    // Whoever goes back at once waits for the copy too.
    work(&mut core, thread.id, || write(&path, "a.slow", "by the agent")).await;
    let prompt = core.said_by(Role::User, thread.id).await[2];
    let back = core.rewind(thread.id, prompt).await.files.unwrap();
    assert_eq!((back.status, back.count), (FilesStatus::Restored, 1), "{:?}", back.reason);
    assert_eq!(fs::read_to_string(path.join("a.slow")).unwrap(), "text");
    core.stop().await;
}
