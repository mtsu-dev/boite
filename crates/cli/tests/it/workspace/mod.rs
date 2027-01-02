//! Folders: what is in them, what changed, and the ones conversations get for themselves.

mod begins;
#[cfg(unix)]
mod cleanup;
#[cfg(target_os = "linux")]
mod copied;
mod copies;
mod found;
mod phone;
mod shown;
mod stops;
mod worktrees;

use crate::core::{Core, Folder, git, repository, write};
use api::{
    Problem, accounts,
    files::{self, Content, FileContent},
    git::{self, GitChangeStatus},
    projects::{self, Project},
    threads::{self, Thread},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read as _, Write as _},
    net::TcpStream,
    path::Path,
};

/// What somebody calls a file. Windows has no name with a tab in it.
const RENAMED: &str = if cfg!(windows) { "new  name é.txt" } else { "new\tname é.txt" };

pub async fn add_project(core: &Core, path: &Path) -> Project {
    core.ask::<projects::Add>(json!({ "path": path })).await
}

/// A conversation with the test agent, in a worktree of its own when `worktree` says which.
pub async fn converse(core: &Core, project: &Project, more: Value) -> Result<Thread, Problem> {
    let accounts = core.call::<accounts::List>(api::Empty {}).await;
    let account = accounts.into_iter().find(|account| account.provider_id == "echo").unwrap();
    let mut params =
        json!({ "projectId": project.id, "providerId": "echo", "accountId": account.id, "subscribe": true });
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    core.attempt::<threads::Create>(params).await.map(|thread| thread.read().unwrap())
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
    // Whoever only looks writes nothing: an agent may be at work with the same index.
    write(&project, ".git/index.lock", "");
    let index = fs::read(project.join(".git/index")).unwrap();
    let status = core.ask::<git::Status>(json!({ "threadId": id })).await;
    let mut seen: Vec<_> =
        status.changes.iter().map(|change| (&*change.path, change.status, change.additions)).collect();
    seen.sort_unstable_by_key(|(path, ..)| *path);
    let expected = [
        (RENAMED, GitChangeStatus::Renamed, Some(0)),
        ("notes/deep.md", GitChangeStatus::Untracked, None),
        ("src/main.rs", GitChangeStatus::Modified, Some(2)),
    ];
    assert_eq!((status.branch.as_deref(), seen), (Some("main"), expected.to_vec()));
    assert_eq!(fs::read(project.join(".git/index")).unwrap(), index);
    fs::remove_file(project.join(".git/index.lock")).unwrap();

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

/// What is before the body of an answer, and the body.
pub fn answered(core: &str, path: &str, headers: &str) -> (String, String) {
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
    // It is looked for once the project is there.
    core.hear::<projects::Updated>(|project| project.0.icon.is_some()).await;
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
