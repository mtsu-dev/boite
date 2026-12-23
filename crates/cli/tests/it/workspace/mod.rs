//! Folders: what is in them, what changed, and the ones conversations get for themselves.

mod copies;
mod phone;

use crate::core::{Core, Folder, git, repository, write};
use api::{
    Problem, ThreadId, accounts, code,
    files::{self, Content, FileContent},
    git::{self, GitChangeStatus},
    projects::{self, Project},
    threads::{self, Thread},
    turns::{self, TurnStatus},
    worktrees::{self, Action, Worktree},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read as _, Write as _},
    net::TcpStream,
    path::Path,
};

/// Git quotes it, and Windows takes no tab.
const RENAMED: &str = if cfg!(windows) { "new name é.txt" } else { "new\tname é.txt" };

async fn add_project(core: &Core, path: &Path) -> Project {
    core.ask::<projects::Add>(json!({ "path": path })).await
}

/// A conversation with the test agent, in a worktree of its own when `worktree` says which.
async fn converse(core: &Core, project: &Project, more: Value) -> Result<Thread, Problem> {
    let accounts = core.call::<accounts::List>(api::Empty {}).await;
    let account = accounts.into_iter().find(|account| account.provider_id == "echo").unwrap();
    let mut params =
        json!({ "projectId": project.id, "providerId": "echo", "accountId": account.id, "subscribe": true });
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    core.attempt::<threads::Create>(params).await.map(|thread| thread.read().unwrap())
}

async fn archive(core: &Core, thread: ThreadId) {
    core.ask::<threads::Archive>(json!({ "threadId": thread })).await;
}

async fn worktrees(core: &Core, project: &Project) -> Vec<Worktree> {
    core.ask::<worktrees::List>(json!({ "projectId": project.id })).await
}

/// Takes the folder of a conversation away. On Windows nobody can while its agent works in there.
async fn remove_folder(core: &Core, thread: &Thread) {
    if cfg!(windows) {
        core.ask::<api::resources::KillTree>(json!({ "threadId": thread.id })).await;
    }
    host::remove_folder(Path::new(&thread.cwd)).unwrap();
}

#[tokio::test]
async fn changes_and_files_are_shown_as_they_are() {
    let folder = Folder::new();
    let project = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;

    write(&project, "src/main.rs", "one\nTWO\nthree\n");
    git(&project, &["mv", "old name.txt", RENAMED]);
    write(&project, "notes/deep.md", "# Notes\n");
    let status = core.ask::<git::Status>(json!({ "threadId": id })).await;
    let mut seen: Vec<_> =
        status.changes.iter().map(|change| (&*change.path, change.status, change.additions)).collect();
    seen.sort_unstable_by_key(|(path, ..)| *path);
    let expected = [
        (RENAMED, GitChangeStatus::Renamed, Some(0)),
        ("notes/", GitChangeStatus::Untracked, None),
        ("src/main.rs", GitChangeStatus::Modified, Some(2)),
    ];
    assert_eq!((status.branch.as_deref(), seen), (Some("main"), expected.to_vec()));

    let diff = core.ask::<git::Diff>(json!({ "threadId": id, "path": "src/main.rs" })).await;
    let diff = serde_json::to_value(diff).unwrap();
    assert_eq!((&diff["oldText"], &diff["newText"]), (&json!("one\ntwo\n"), &json!("one\nTWO\nthree\n")));

    let list = core.ask::<files::List>(json!({ "threadId": id })).await;
    assert_eq!(list.iter().map(|entry| &*entry.name).collect::<Vec<_>>(), [".git", "notes", "src", RENAMED]);

    let read = async |path: &str| core.ask::<files::Read>(json!({ "threadId": id, "path": path })).await;
    let FileContent { content: Content::Text { .. }, .. } = read("src/main.rs").await else { panic!() };
    let written = json!({ "threadId": id, "path": "src/main.rs", "text": "mine\n" });
    core.ask::<files::Write>(written).await;
    assert_eq!(fs::read_to_string(project.join("src/main.rs")).unwrap(), "mine\n");

    write(&project, "sound.wav", b"RIFF and more");
    let FileContent { content: Content::Audio(sound), .. } = read("sound.wav").await else { panic!() };
    assert_eq!(fetch(&core.url, &sound.url, "Range: bytes=5-7\r\n"), ("206".into(), "and".into()));
    assert_eq!(fetch(&core.url, &sound.url, "").1, "RIFF and more");

    for path in ["../data/core.json", "/etc/passwd"] {
        core.refused::<files::List>(json!({ "threadId": id, "path": path })).await;
    }
    host::link_folder(&folder.data(), &project.join("way out")).unwrap();
    core.refused::<files::Read>(json!({ "threadId": id, "path": "way out/core.json" })).await;
    // An address stands for the file somebody was allowed to read, not for what takes its place.
    write(&project, "media/sound.wav", b"RIFF and more");
    let FileContent { content: Content::Audio(sound), .. } = read("media/sound.wav").await else { panic!() };
    fs::rename(project.join("media"), project.join("moved")).unwrap();
    fs::write(folder.data().join("sound.wav"), "private").unwrap();
    host::link_folder(&folder.data(), &project.join("media")).unwrap();
    assert_eq!(fetch(&core.url, &sound.url, "").0, "404");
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
    let mut answer = vec![];
    stream.read_to_end(&mut answer).unwrap();
    let answer = String::from_utf8_lossy(&answer);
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
    core.refused::<worktrees::Remove>(removal(true)).await;
    for thread in [clean.id, committed.id, dirty.id, gone.id] {
        archive(&core, thread).await;
    }
    core.refused::<worktrees::Remove>(removal(false)).await;

    let report = core.ask::<worktrees::Cleanup>(json!({ "apply": true })).await;
    let action = |path: &str| report.items.iter().find(|item| item.path == path).map(|item| (item.action, item.done));
    assert_eq!(action(&clean.cwd), Some((Action::Remove, Some(true))));
    assert_eq!(action(&committed.cwd), Some((Action::Retire, Some(true))));
    assert_eq!(action(&gone.cwd), Some((Action::Retire, Some(true))));
    assert_eq!(action(&dirty.cwd), Some((Action::Keep, None)));
    assert!(!Path::new(&clean.cwd).exists() && !Path::new(&committed.cwd).exists());
    assert_eq!(git(&path, &["show", "committed:work.txt"]), "committed");
    assert_eq!(git(&path, &["show", "gone:work.txt"]), "committed");

    assert!(core.ask::<worktrees::Remove>(removal(true)).await.branch_deleted);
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
    assert_eq!(core.turn(thread.id, "hello").await.status, TurnStatus::Done);

    remove_folder(&core, &thread).await;
    assert_eq!(core.turn(thread.id, "again").await.status, TurnStatus::Done);
    assert!(Path::new(&thread.cwd).join("src/main.rs").exists());

    remove_folder(&core, &thread).await;
    git(&path, &["worktree", "prune"]);
    git(&path, &["branch", "-D", "mine"]);
    let again = json!({ "threadId": thread.id, "prompt": "and again" });
    let refused = core.refused::<turns::Start>(again).await;
    let gone = json!({ "threadId": thread.id, "cwd": thread.cwd, "reason": "cwd-gone", "field": "cwd",
        "expected": "an existing folder" });
    assert_eq!((refused.code, refused.data), (code::REFUSED, Some(gone)));
    let row = core.hear::<threads::Updated>(|row| row.0.read().unwrap().folder_gone.is_some()).await.0.read().unwrap();
    let gone = row.folder_gone.unwrap();
    assert_eq!((gone.path, gone.turn_id, gone.worktree), (thread.cwd.clone(), None, true));

    let recover = |action: &str| json!({ "threadId": thread.id, "action": action, "projectId": thread.project_id });
    let still = core.ask::<worktrees::RecoverFolder>(recover("check")).await.read().unwrap();
    assert!(still.folder_gone.is_some(), "it waits for as long as nothing is there");
    let row = core.ask::<worktrees::RecoverFolder>(recover("folder")).await.read().unwrap();
    assert_eq!((Path::new(&row.cwd), row.folder_gone), (&*path, None));
    assert_eq!(core.turn(thread.id, "here now").await.status, TurnStatus::Done);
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

    let found = core.ask::<projects::ListFiles>(json!({ "projectId": project.id, "query": "main" })).await;
    assert_eq!((found.files, found.capped), (vec!["src/main.rs".to_string()], false));
    let browsed = core.ask::<projects::Browse>(json!({ "path": path })).await;
    assert_eq!(browsed.parent.as_deref(), path.parent().and_then(Path::to_str));
    let icon = serde_json::to_value(core.ask::<projects::Icon>(one.clone()).await).unwrap().to_string();
    assert!(icon.contains("data:image/svg+xml;base64,"), "{icon}");
    let problem = core.refused::<projects::Add>(json!({ "path": path.join("favicon.svg") })).await;
    assert_eq!(problem.data.unwrap()["field"], "path");

    let category = core.ask::<projects::AddCategory>(json!({ "name": "Games" })).await;
    let placed = json!({ "projectId": project.id, "categoryId": category.id });
    core.ask::<projects::SetCategory>(placed).await;
    let moved = core.hear::<projects::Updated>(|project| project.0.category.is_some()).await;
    assert_eq!(moved.0.category.as_ref(), Some(&category.id));
    core.ask::<projects::RemoveCategory>(json!({ "categoryId": category.id })).await;
    core.hear::<projects::Updated>(|project| project.0.category.is_none()).await;

    let home = core.call::<projects::Drafts>(api::Empty {}).await;
    let draft = converse(&core, &home, json!({})).await.unwrap();
    assert!(Path::new(&draft.cwd).starts_with(&drafts) && draft.cwd != drafts, "{}", draft.cwd);

    let thread = converse(&core, &project, json!({ "title": "Kept" })).await.unwrap();
    core.ask::<projects::Remove>(one).await;
    let again = add_project(&core, &path).await;
    let list = core.ask::<threads::List>(json!({ "projectId": again.id })).await.read().unwrap();
    assert_eq!(list.iter().map(|thread| thread.id).collect::<Vec<_>>(), [thread.id]);
    core.stop().await;
}
