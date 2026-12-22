//! Folders: what is in them, what changed, and the ones conversations get for themselves.

use crate::{
    attachments::emptied,
    core::{Core, Folder, record},
};
use api::{
    Method, Problem, ThreadId, TurnId, accounts,
    branches::{self, FilesStatus},
    files::{self, Content, FileContent},
    git::{self, GitChangeStatus},
    messages::Role,
    projects::{self, Project},
    questions,
    threads::{self, Thread},
    turns::TurnStatus,
    worktrees::{self, Action, Worktree},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read as _, Write as _},
    net::TcpStream,
    path::{Path, PathBuf},
    process::Command,
};

/// Git as a person who set nothing up has it.
pub fn git(folder: &Path, args: &[&str]) -> String {
    let identity = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "-c", "init.defaultBranch=main"];
    let output = Command::new("git").current_dir(folder).args(identity).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn write(folder: &Path, name: &str, text: impl AsRef<[u8]>) {
    fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
    fs::write(folder.join(name), text).unwrap();
}

/// The project of a test, with a first commit.
pub fn repository(folder: &Folder) -> PathBuf {
    let project = folder.path().canonicalize().unwrap().join("project");
    write(&project, "src/main.rs", "one\ntwo\n");
    write(&project, "old name.txt", "a file that will have another name\n".repeat(5));
    git(&project, &["init", "-q"]);
    git(&project, &["add", "."]);
    git(&project, &["commit", "-q", "-m", "first"]);
    project
}

pub async fn attempt<M: Method>(core: &Core, params: Value) -> Result<M::Answer, Problem> {
    let answer = core.client.call::<M>(&serde_json::from_value(params).unwrap()).await?;
    record("result", M::NAME, &serde_json::to_string(&answer).unwrap());
    Ok(answer)
}

pub async fn ask<M: Method>(core: &Core, params: Value) -> M::Answer {
    attempt::<M>(core, params).await.unwrap_or_else(|problem| panic!("{}: {problem:?}", M::NAME))
}

/// Why it was refused.
pub async fn refused<M: Method>(core: &Core, params: Value) -> Problem {
    attempt::<M>(core, params).await.err().unwrap_or_else(|| panic!("{} was not refused", M::NAME))
}

async fn add_project(core: &Core, path: &Path) -> Project {
    ask::<projects::Add>(core, json!({ "path": path })).await
}

/// A conversation with the test agent, in a worktree of its own when `worktree` says which.
async fn converse(core: &Core, project: &Project, more: Value) -> Result<Thread, Problem> {
    let accounts = core.call::<accounts::List>(api::Empty {}).await;
    let account = accounts.into_iter().find(|account| account.provider_id == "echo").unwrap();
    let mut params =
        json!({ "projectId": project.id, "providerId": "echo", "accountId": account.id, "subscribe": true });
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    attempt::<threads::Create>(core, params).await.map(|thread| thread.read().unwrap())
}

async fn archive(core: &Core, thread: ThreadId) {
    ask::<threads::Archive>(core, json!({ "threadId": thread })).await;
}

async fn worktrees(core: &Core, project: &Project) -> Vec<Worktree> {
    ask::<worktrees::List>(core, json!({ "projectId": project.id })).await
}

#[tokio::test]
async fn changes_and_files_are_shown_as_they_are() {
    let folder = Folder::new();
    let project = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;

    write(&project, "src/main.rs", "one\nTWO\nthree\n");
    git(&project, &["mv", "old name.txt", "new\tname é.txt"]);
    write(&project, "notes/deep.md", "# Notes\n");
    let status = ask::<git::Status>(&core, json!({ "threadId": id })).await;
    let mut seen: Vec<_> =
        status.changes.iter().map(|change| (&*change.path, change.status, change.additions)).collect();
    seen.sort_unstable_by_key(|(path, ..)| *path);
    let expected = [
        ("new\tname é.txt", GitChangeStatus::Renamed, Some(0)),
        ("notes/", GitChangeStatus::Untracked, None),
        ("src/main.rs", GitChangeStatus::Modified, Some(2)),
    ];
    assert_eq!((status.branch.as_deref(), seen), (Some("main"), expected.to_vec()));

    let diff = ask::<git::Diff>(&core, json!({ "threadId": id, "path": "src/main.rs" })).await;
    let diff = serde_json::to_value(diff).unwrap();
    assert_eq!((&diff["oldText"], &diff["newText"]), (&json!("one\ntwo\n"), &json!("one\nTWO\nthree\n")));

    let list = ask::<files::List>(&core, json!({ "threadId": id })).await;
    assert_eq!(list.iter().map(|entry| &*entry.name).collect::<Vec<_>>(), [".git", "notes", "src", "new\tname é.txt"]);

    let read = async |path: &str| ask::<files::Read>(&core, json!({ "threadId": id, "path": path })).await;
    let FileContent { content: Content::Text { .. }, .. } = read("src/main.rs").await else { panic!() };
    let written = json!({ "threadId": id, "path": "src/main.rs", "text": "mine\n" });
    ask::<files::Write>(&core, written).await;
    assert_eq!(fs::read_to_string(project.join("src/main.rs")).unwrap(), "mine\n");

    write(&project, "sound.wav", b"RIFF and more");
    let FileContent { content: Content::Audio(sound), .. } = read("sound.wav").await else { panic!() };
    assert_eq!(fetch(&core.url, &sound.url, "Range: bytes=5-7\r\n"), ("206".into(), "and".into()));
    assert_eq!(fetch(&core.url, &sound.url, "").1, "RIFF and more");

    for path in ["../data/core.json", "/etc/passwd"] {
        refused::<files::List>(&core, json!({ "threadId": id, "path": path })).await;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(folder.data(), project.join("way out")).unwrap();
        refused::<files::Read>(&core, json!({ "threadId": id, "path": "way out/core.json" })).await;
        // An address stands for the file somebody was allowed to read, not for what takes its place.
        write(&project, "media/sound.wav", b"RIFF and more");
        let FileContent { content: Content::Audio(sound), .. } = read("media/sound.wav").await else { panic!() };
        fs::rename(project.join("media"), project.join("moved")).unwrap();
        fs::write(folder.data().join("sound.wav"), "private").unwrap();
        std::os::unix::fs::symlink(folder.data(), project.join("media")).unwrap();
        assert_eq!(fetch(&core.url, &sound.url, "").0, "404");
    }
    core.stop().await;
}

/// The status and the body of an address of the core.
pub fn fetch(core: &str, path: &str, headers: &str) -> (String, String) {
    let (head, body) = answered(core, path, headers);
    (head.split(' ').nth(1).unwrap().into(), body)
}

/// One header of an answer.
pub fn head(core: &str, path: &str, name: &str) -> String {
    let (head, _) = answered(core, path, "");
    let found =
        head.lines().filter_map(|line| line.split_once(": ")).find(|(header, _)| header.eq_ignore_ascii_case(name));
    found.unwrap_or_else(|| panic!("no {name} in {head}")).1.into()
}

fn answered(core: &str, path: &str, headers: &str) -> (String, String) {
    let host = core.trim_start_matches("http://");
    let mut stream = TcpStream::connect(host).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{headers}\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.into(), body.into())
}

#[tokio::test]
async fn a_conversation_has_a_worktree_until_nothing_in_it_is_missing_elsewhere() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let worktree = |branch: &str| json!({ "worktree": { "branch": branch } });

    let clean = converse(&core, &project, json!({ "title": "Fix the Login!", "worktree": {} })).await.unwrap();
    assert!(clean.branch.as_ref().unwrap().starts_with("boite/fix-the-login-"), "{:?}", clean.branch);
    let folder_of = Path::new(&clean.cwd).file_name().unwrap().to_string_lossy();
    assert!(folder_of.starts_with("wt-"), "the branch gets a better name later: {folder_of}");
    assert_eq!(clean.worktree_start.unwrap().commit, git(&path, &["rev-parse", "HEAD"]));
    assert_eq!(git(Path::new(&clean.cwd), &["branch", "--show-current"]), clean.branch.unwrap());
    assert_eq!(git(&path, &["status", "--porcelain"]), "", "the project does not see its worktrees");
    let committed = converse(&core, &project, worktree("committed")).await.unwrap();
    let dirty = converse(&core, &project, worktree("dirty")).await.unwrap();
    let gone = converse(&core, &project, worktree("gone")).await.unwrap();
    converse(&core, &project, worktree("dirty")).await.unwrap_err();
    converse(&core, &project, worktree("no..name")).await.unwrap_err();

    for thread in [&committed, &gone] {
        write(Path::new(&thread.cwd), "work.txt", "committed");
        git(Path::new(&thread.cwd), &["add", "."]);
        git(Path::new(&thread.cwd), &["commit", "-q", "-m", thread.branch.as_ref().unwrap()]);
    }
    fs::remove_dir_all(&gone.cwd).unwrap();
    write(Path::new(&dirty.cwd), "work.txt", "nowhere else");
    let state = |list: &[Worktree], id| {
        let found = list.iter().find(|worktree| worktree.thread_id == Some(id)).unwrap();
        (found.dirty, found.unmerged)
    };
    let list = worktrees(&core, &project).await;
    let states = [clean.id, committed.id, dirty.id, gone.id].map(|id| state(&list, id));
    assert_eq!(states, [(false, false), (false, true), (true, false), (false, true)]);

    let removal = |force: bool| json!({ "projectId": project.id, "path": dirty.cwd, "force": force });
    refused::<worktrees::Remove>(&core, removal(true)).await;
    for thread in [clean.id, committed.id, dirty.id, gone.id] {
        archive(&core, thread).await;
    }
    refused::<worktrees::Remove>(&core, removal(false)).await;

    let report = ask::<worktrees::Cleanup>(&core, json!({ "apply": true })).await;
    let action = |path: &str| report.items.iter().find(|item| item.path == path).map(|item| (item.action, item.done));
    assert_eq!(action(&clean.cwd), Some((Action::Remove, Some(true))));
    assert_eq!(action(&committed.cwd), Some((Action::Retire, Some(true))));
    assert_eq!(action(&gone.cwd), Some((Action::Retire, Some(true))));
    assert_eq!(action(&dirty.cwd), Some((Action::Keep, None)));
    assert!(!Path::new(&clean.cwd).exists() && !Path::new(&committed.cwd).exists());
    assert_eq!(git(&path, &["show", "committed:work.txt"]), "committed");
    assert_eq!(git(&path, &["show", "gone:work.txt"]), "committed");

    assert!(ask::<worktrees::Remove>(&core, removal(true)).await.branch_deleted);
    let kept = core.call::<worktrees::Recoveries>(api::Empty {}).await;
    let [kept] = &kept[..] else { panic!("{kept:?}") };
    assert_eq!(git(&path, &["show", &format!("{}:work.txt", kept.recovery_path)]), "nowhere else");
    assert_eq!(kept.path, dirty.cwd);
    core.stop().await;
}

#[tokio::test]
async fn a_worktree_comes_back_for_the_next_turn_or_a_person_chooses() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let thread = converse(&core, &project, json!({ "worktree": { "branch": "mine" } })).await.unwrap();
    let turn = core.prompt(thread.id, "hello").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);

    fs::remove_dir_all(&thread.cwd).unwrap();
    let turn = core.prompt(thread.id, "again").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(Path::new(&thread.cwd).join("src/main.rs").exists());

    fs::remove_dir_all(&thread.cwd).unwrap();
    git(&path, &["worktree", "prune"]);
    git(&path, &["branch", "-D", "mine"]);
    let turn = core.prompt(thread.id, "and again").await;
    let turn = core.finished(turn.id).await;
    assert!(turn.status == TurnStatus::Error && turn.error.unwrap().contains(&thread.cwd));
    let row = core.hear::<threads::Updated>(|row| row.0.read().unwrap().folder_gone.is_some()).await.0.read().unwrap();
    let gone = row.folder_gone.unwrap();
    assert_eq!((gone.path, gone.turn_id, gone.worktree), (thread.cwd.clone(), Some(turn.id), true));

    let recover = |action: &str| json!({ "threadId": thread.id, "action": action });
    refused::<worktrees::RecoverFolder>(&core, recover("check")).await;
    let row = ask::<worktrees::RecoverFolder>(&core, recover("folder")).await.read().unwrap();
    assert_eq!((Path::new(&row.cwd), row.folder_gone), (&*path, None));
    let turn = core.prompt(thread.id, "here now").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    core.stop().await;
}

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
    let next = core.prompt(thread.id, "more").await;
    core.finished(next.id).await;

    let trees = "SELECT data ->> '$.before.tree', data ->> '$.after.tree' FROM checkpoints WHERE id = ?1";
    let (from, to): (String, String) =
        folder.journal().query_row(trees, [turn.to_string()], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    assert_eq!(git(&path, &["diff-tree", "-r", "--name-status", &from, &to]), "A\tmade.txt");
    assert_eq!(git(&path, &["show", &format!("{from}:src/main.rs")]), "the person's");
    fs::remove_file(path.join("made.txt")).unwrap();
    assert_eq!((git(&path, &["status", "--porcelain"]), git(&path, &["ls-files", "--stage"])), before);
    assert_eq!(git(&path, &["log", "--all", "--format=%s"]), "first");
    core.stop().await;
}

/// A turn whose agent does `something` to the files.
async fn work(core: &mut Core, thread: ThreadId, something: impl FnOnce()) -> TurnId {
    let turn = core.prompt(thread, "/ask go on?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    something();
    let answer = json!({ "threadId": thread, "questionId": asked.id, "optionIds": [], "text": "yes" });
    ask::<questions::Answer>(core, answer).await;
    core.finished(turn.id).await;
    turn.id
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
    let forth = ask::<branches::Unrewind>(&core, point.clone()).await;
    assert_eq!((forth.files.count, state()), (2, left()));

    // What the person did since is never lost: then all of it stays as it is.
    core.rewind(id, prompts[1]).await;
    write(&path, "made.txt", "mine");
    let problem = refused::<branches::Unrewind>(&core, point.clone()).await;
    assert!(problem.message.starts_with("made.txt changed"), "{}", problem.message);
    assert_eq!((core.messages(id).await.len(), read("src/main.rs").as_deref()), (2, Some("edited")));
    fs::remove_file(path.join("made.txt")).unwrap();
    assert_eq!((ask::<branches::Unrewind>(&core, point).await.files.count, state()), (2, left()));

    // Going back changes the messages even so, and says what it left.
    write(&path, "made.txt", "mine");
    let back = core.rewind(id, prompts[0]).await.files.unwrap();
    assert_eq!((back.status, read("src/main.rs").as_deref()), (FilesStatus::Unavailable, Some("edited twice")));
    assert!(back.reason.unwrap().starts_with("made.txt changed") && back.busy.is_none());
    assert_eq!(core.messages(id).await.len(), 0);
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
    ask::<threads::Remove>(&core, json!({ "threadId": id })).await;
    core.stop().await;
    folder.journal().execute_batch("UPDATE trash SET at = 0; UPDATE timers SET at = 0").unwrap();
    let core = Core::start(&folder).await;
    emptied(&copies).await;
    core.stop().await;
}

#[tokio::test]
async fn a_folder_around_the_core_has_no_copy() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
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
async fn a_fork_has_a_worktree_that_starts_where_its_source_is() {
    let folder = Folder::new();
    let path = repository(&folder);
    let mut core = Core::start(&folder).await;
    let project = add_project(&core, &path).await;
    let source = converse(&core, &project, json!({ "title": "One", "worktree": {} })).await.unwrap();
    let turn = core.prompt(source.id, "hello").await;
    core.finished(turn.id).await;
    write(Path::new(&source.cwd), "work.txt", "committed");
    git(Path::new(&source.cwd), &["add", "."]);
    git(Path::new(&source.cwd), &["commit", "-q", "-m", "work"]);

    let last = core.said_by(Role::Assistant, source.id).await[0];
    let point = json!({ "threadId": source.id, "messageId": last, "worktree": true });
    let fork = ask::<branches::Fork>(&core, point).await.read().unwrap();
    assert!(fork.title.ends_with(" (fork)"), "{}", fork.title);
    assert_eq!(fork.fork_origin.unwrap().mode, branches::Memory::Seeded);
    assert!(fork.cwd != source.cwd && fork.branch != source.branch);
    assert_eq!(fs::read_to_string(Path::new(&fork.cwd).join("work.txt")).unwrap(), "committed");
    let turn = core.prompt(fork.id, "and here?").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert!(core.last_words(fork.id).await.contains("User: hello\n"), "a new agent is told what was said");
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_is_ready_still_waits_for_the_copy_of_the_files() {
    let folder = Folder::new();
    let path = repository(&folder);
    // Git takes a second to read such a file.
    git(&path, &["config", "filter.slow.clean", "sleep 1; cat"]);
    write(&path, ".git/info/attributes", "*.slow filter=slow\n");
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let turn = core.prompt(thread.id, "hello").await;
    core.finished(turn.id).await;

    write(&path, "a.slow", "text");
    let turn = core.prompt(thread.id, "and now").await;
    let turn = core.finished(turn.id).await;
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

#[tokio::test]
async fn projects_are_put_in_order_and_come_back_with_their_conversations() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, "favicon.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"/>");
    let drafts = folder.path().join("drafts").to_string_lossy().into_owned();
    let mut core = Core::start_with(&folder, [("BOITE_DRAFTS_DIR", drafts.clone())]).await;
    let project = add_project(&core, &path).await;
    let one = json!({ "projectId": project.id });

    let found = ask::<projects::ListFiles>(&core, json!({ "projectId": project.id, "query": "main" })).await;
    assert_eq!((found.files, found.capped), (vec!["src/main.rs".to_string()], false));
    let browsed = ask::<projects::Browse>(&core, json!({ "path": path })).await;
    assert_eq!(browsed.parent.as_deref(), path.parent().and_then(Path::to_str));
    let icon = serde_json::to_value(ask::<projects::Icon>(&core, one.clone()).await).unwrap().to_string();
    assert!(icon.contains("data:image/svg+xml;base64,"), "{icon}");
    let problem = refused::<projects::Add>(&core, json!({ "path": path.join("favicon.svg") })).await;
    assert_eq!(problem.data.unwrap()["field"], "path");

    let category = ask::<projects::AddCategory>(&core, json!({ "name": "Games" })).await;
    let placed = json!({ "projectId": project.id, "categoryId": category.id });
    ask::<projects::SetCategory>(&core, placed).await;
    let moved = core.hear::<projects::Updated>(|project| project.0.category.is_some()).await;
    assert_eq!(moved.0.category.as_ref(), Some(&category.id));
    ask::<projects::RemoveCategory>(&core, json!({ "categoryId": category.id })).await;
    core.hear::<projects::Updated>(|project| project.0.category.is_none()).await;

    let home = core.call::<projects::Drafts>(api::Empty {}).await;
    let draft = converse(&core, &home, json!({})).await.unwrap();
    assert!(Path::new(&draft.cwd).starts_with(&drafts) && draft.cwd != drafts, "{}", draft.cwd);

    let thread = converse(&core, &project, json!({ "title": "Kept" })).await.unwrap();
    ask::<projects::Remove>(&core, one).await;
    let again = add_project(&core, &path).await;
    let list = ask::<threads::List>(&core, json!({ "projectId": again.id })).await.read().unwrap();
    assert_eq!(list.iter().map(|thread| thread.id).collect::<Vec<_>>(), [thread.id]);
    core.stop().await;
}
