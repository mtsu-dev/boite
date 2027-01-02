//! What a person is told of a file that cannot be shown or saved, and the address of one that is not text.

use super::{add_project, converse, fetch, head};
use crate::core::{Core, Folder, git, repository, write};
use api::{
    Problem, ThreadId,
    files::{self, Content, FileContent},
    git::{Diff, GitChange, GitChangeStatus, GitDiff, Status},
};
use serde_json::json;
#[cfg(unix)]
use std::time::Duration;
use std::{fs, path::Path};

/// A conversation in a folder of a repository.
async fn talk_in(core: &Core, path: &Path) -> ThreadId {
    converse(core, &add_project(core, path).await, json!({})).await.unwrap().id
}

async fn changes(core: &Core, id: ThreadId) -> Vec<GitChange> {
    core.ask::<Status>(json!({ "threadId": id })).await.changes
}

fn paths(changes: &[GitChange]) -> Vec<&str> {
    changes.iter().map(|change| &*change.path).collect()
}

/// As the page asks for it, with the origin that its list gave.
async fn diff(core: &Core, id: ThreadId, path: &str) -> Result<GitDiff, Problem> {
    core.attempt::<Diff>(json!({ "threadId": id, "path": path, "oldPath": null })).await
}

fn sides(diff: &GitDiff) -> (Option<&str>, Option<&str>) {
    (diff.old_text.as_deref(), diff.new_text.as_deref())
}

/// What a page says in the language of the person.
fn says(refused: Result<GitDiff, Problem>) -> String {
    refused.unwrap_err().data.unwrap()["says"].as_str().unwrap().into()
}

#[tokio::test]
async fn a_new_folder_is_listed_file_by_file() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    write(&path, ".gitignore", "*.log\n");
    write(&path, "docs/guide.md", "one\n");
    write(&path, "docs/deep/er.md", "two\n");
    write(&path, "docs/noise.log", "three\n");
    git(&path, &["init", "-q", "tool"]);
    write(&path, "tool/a.txt", "a\n");
    for file in 0..1001 {
        write(&path, &format!("many/{file}.txt"), "");
    }
    let listed = changes(&core, id).await;
    assert_eq!(paths(&listed), [".gitignore", "docs/deep/er.md", "docs/guide.md", "many/", "tool/"]);
    assert!(listed.iter().all(|change| change.status == GitChangeStatus::Untracked));
    assert_eq!(sides(&diff(&core, id, "docs/guide.md").await.unwrap()), (None, Some("one\n")));
    assert_eq!(says(diff(&core, id, "many/").await), "diff-folder");
    assert_eq!(says(diff(&core, id, "tool/").await), "diff-repository");
    assert_eq!(says(diff(&core, id, "nobody.txt").await), "diff-gone");
    core.stop().await;
}

#[tokio::test]
async fn a_folder_inside_a_repository_names_each_change() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, "new/in/c.txt", "c\n");
    write(&path, "src/main.rs", "changed\n");
    let core = Core::start(&folder).await;
    let id = talk_in(&core, &path.join("new")).await;
    assert_eq!(paths(&changes(&core, id).await), ["../src/main.rs", "in/c.txt"]);
    assert_eq!(sides(&diff(&core, id, "in/c.txt").await.unwrap()), (None, Some("c\n")));
    assert_eq!(says(diff(&core, id, "../src/main.rs").await), "diff-outside");
    // With too many files to name each, the folder itself has a name.
    for file in 0..1001 {
        write(&path, &format!("new/in/{file}.txt"), "");
    }
    assert_eq!(paths(&changes(&core, id).await), ["../src/main.rs", "./"]);
    assert_eq!(says(diff(&core, id, "./").await), "diff-folder");
    core.stop().await;
}

#[tokio::test]
async fn a_folder_that_the_repository_around_ignores_is_outside_of_it() {
    let folder = Folder::new();
    let path = repository(&folder);
    write(&path, ".gitignore", "work/\nkept/\n");
    write(&path, "work/one/a.txt", "a\n");
    write(&path, "kept/a.txt", "a\n");
    git(&path, &["add", "-f", ".gitignore", "kept/a.txt"]);
    git(&path, &["commit", "-qm", "Ignore"]);
    write(&path, "kept/a.txt", "b\n");
    let core = Core::start(&folder).await;
    let id = talk_in(&core, &path.join("work/one")).await;
    let refused = core.refused::<Status>(json!({ "threadId": id })).await;
    assert_eq!(refused.data.unwrap()["reason"], "not-a-repository");
    // One whose files were added all the same is a part of it.
    let id = talk_in(&core, &path.join("kept")).await;
    assert_eq!(paths(&changes(&core, id).await), ["a.txt"]);
    core.stop().await;
}

#[tokio::test]
async fn a_repository_inside_another_says_where_it_stands() {
    let folder = Folder::new();
    let path = repository(&folder);
    let library = folder.path().join("library");
    fs::create_dir(&library).unwrap();
    git(&library, &["init", "-q"]);
    write(&library, "lib.txt", "one\n");
    git(&library, &["add", "."]);
    git(&library, &["commit", "-qm", "One"]);
    git(&path, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", library.to_str().unwrap(), "lib"]);
    git(&path, &["commit", "-qm", "Add it"]);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    write(&path, "lib/lib.txt", "two\n");
    assert_eq!(paths(&changes(&core, id).await), ["lib"]);
    assert_eq!(says(diff(&core, id, "lib").await), "diff-repository");
    git(&path.join("lib"), &["commit", "-qam", "Two"]);
    let moved = diff(&core, id, "lib").await.unwrap();
    let (Some(old), Some(new)) = sides(&moved) else { panic!("{moved:?}") };
    assert!(old.starts_with("Subproject commit ") && new.starts_with("Subproject commit ") && old != new, "{moved:?}");
    core.stop().await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_file_whose_name_is_not_utf_8_opens_by_how_it_is_shown() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};
    let folder = Folder::new();
    let path = repository(&folder);
    let at = |name: &[u8]| path.join(OsStr::from_bytes(name));
    for (name, text) in [(&b"gone\xe9.txt"[..], "gone\n"), (b"kept\xe9.txt", "one\n")] {
        fs::write(at(name), text).unwrap();
    }
    git(&path, &["add", "."]);
    git(&path, &["commit", "-qm", "Names"]);
    fs::remove_file(at(b"gone\xe9.txt")).unwrap();
    fs::write(at(b"kept\xe9.txt"), "two\n").unwrap();
    fs::create_dir(at(b"caf\xe9")).unwrap();
    fs::write(at(b"caf\xe9/menu\xe9.txt"), "new\n").unwrap();
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    for (shown, wanted) in [
        ("gone\u{fffd}.txt", (Some("gone\n"), None)),
        ("kept\u{fffd}.txt", (Some("one\n"), Some("two\n"))),
        ("caf\u{fffd}/menu\u{fffd}.txt", (None, Some("new\n"))),
    ] {
        assert!(paths(&changes(&core, id).await).contains(&shown));
        assert_eq!(sides(&diff(&core, id, shown).await.unwrap()), wanted, "{shown}");
    }
    let read = core.ask::<files::Read>(json!({ "threadId": id, "path": "kept\u{fffd}.txt" })).await;
    assert!(matches!(read.content, Content::Text { text, .. } if text == "two\n"));
    core.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_that_may_be_run_now_says_so() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    assert_eq!(diff(&core, id, "src/main.rs").await.unwrap().executable, None);
    fs::set_permissions(path.join("src/main.rs"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(diff(&core, id, "src/main.rs").await.unwrap().executable, Some(true));
    git(&path, &["commit", "-qam", "Run it"]);
    fs::set_permissions(path.join("src/main.rs"), fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(diff(&core, id, "src/main.rs").await.unwrap().executable, Some(false));
    git(&path, &["config", "core.fileMode", "false"]);
    assert_eq!(diff(&core, id, "src/main.rs").await.unwrap().executable, None, "the disk does not know");
    core.stop().await;
}

#[tokio::test]
async fn a_repository_that_lost_its_objects_is_said_to_be_damaged() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    fs::remove_dir_all(path.join(".git/objects")).unwrap();
    fs::create_dir(path.join(".git/objects")).unwrap();
    let refused = core.refused::<Status>(json!({ "threadId": id })).await;
    assert_eq!(refused.data.unwrap()["says"], "git-broken", "{}", refused.message);
    core.stop().await;
}

#[tokio::test]
async fn a_text_in_utf_16_is_read_compared_and_saved_as_it_is() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let written = |text: &str, mark: &str, is_big: bool| -> Vec<u8> {
        let units = format!("{mark}{text}").encode_utf16().collect::<Vec<_>>();
        units.into_iter().flat_map(|unit| if is_big { unit.to_be_bytes() } else { unit.to_le_bytes() }).collect()
    };
    for (mark, is_big) in [("\u{feff}", false), ("\u{feff}", true), ("", false), ("", true)] {
        write(&path, "notes.txt", written("caf\u{e9}\r\n", mark, is_big));
        let read = core.ask::<files::Read>(json!({ "threadId": id, "path": "notes.txt" })).await;
        let Content::Text { text, lossy: false, .. } = read.content else { panic!("{read:?}") };
        assert_eq!(text, "caf\u{e9}\r\n");
        assert_eq!(sides(&diff(&core, id, "notes.txt").await.unwrap()), (None, Some("caf\u{e9}\r\n")));
        core.ask::<files::Write>(json!({ "threadId": id, "path": "notes.txt", "text": "th\u{e9}\r\n" })).await;
        assert_eq!(fs::read(path.join("notes.txt")).unwrap(), written("th\u{e9}\r\n", mark, is_big));
    }
    // One that only changed its letters for others has no line to show.
    let was = fs::read_to_string(path.join("src/main.rs")).unwrap();
    write(&path, "src/main.rs", written(&was, "\u{feff}", false));
    let same = diff(&core, id, "src/main.rs").await.unwrap();
    assert!(same.binary && sides(&same) == (None, None), "{same:?}");
    core.stop().await;
}

#[tokio::test]
async fn a_file_that_cannot_be_shown_says_why() {
    let folder = Folder::new();
    repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let why = async |file: &str| {
        let refused = core.refused::<files::Read>(json!({ "threadId": id, "path": file })).await;
        assert_eq!(refused.data.unwrap()["path"], file);
        refused.message
    };
    // The interface knows each of them by its words.
    assert_eq!(why("nobody.txt").await, "files.read path does not exist: nobody.txt");
    assert_eq!(why("src").await, "files.read path is not a file: src");
    assert_eq!(why("../data").await, "files.read path leaves the thread's working directory: ../data");
    let list = |path: &str| json!({ "threadId": id, "path": path });
    let refused = core.refused::<files::List>(list("src/main.rs")).await;
    assert_eq!(refused.message, "files.list path is not a directory: src/main.rs");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let path = folder.path().join("project");
        let pipe = std::process::Command::new("mkfifo").arg(path.join("pipe")).status();
        assert!(pipe.unwrap().success());
        let said = tokio::time::timeout(Duration::from_secs(5), why("pipe")).await;
        assert_eq!(said.expect("it waits for no writer"), "files.read path is not a file: pipe");

        write(&path, "locked.txt", "kept");
        let locked = path.join("locked.txt");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // The administrator reads and writes all the same.
        if fs::read(&locked).is_err() {
            assert_eq!(why("locked.txt").await, "files.read path cannot be read by this user: locked.txt");
            let save = json!({ "threadId": id, "path": "locked.txt", "text": "lost" });
            let refused = core.refused::<files::Write>(save).await;
            assert_eq!(refused.message, "files.write path cannot be written by this user: locked.txt");
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(fs::read_to_string(&locked).unwrap(), "kept");
        }
    }
    core.stop().await;
}

#[tokio::test]
async fn the_mark_of_a_text_of_windows_is_kept_and_not_shown() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    for (there, saved) in [("\u{feff}# One", "\u{feff}# Two"), ("# One", "# Two")] {
        write(&path, "notes.md", there);
        let read = core.ask::<files::Read>(json!({ "threadId": id, "path": "notes.md" })).await;
        let Content::Text { text, .. } = read.content else { panic!("{read:?}") };
        assert_eq!(text, "# One");
        let save = json!({ "threadId": id, "path": "notes.md", "text": "# Two" });
        let written = core.ask::<files::Write>(save).await;
        assert_eq!(fs::read_to_string(path.join("notes.md")).unwrap(), saved);
        assert_eq!(written.bytes, saved.len() as u64);
    }
    core.stop().await;
}

#[tokio::test]
async fn a_file_that_is_to_be_new_takes_the_place_of_none() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let save = |text: &str| json!({ "threadId": id, "path": "plan.md", "text": text, "onlyNew": true });
    core.ask::<files::Write>(save("# One")).await;
    let refused = core.refused::<files::Write>(save("# Two")).await;
    assert_eq!(refused.message, "files.write path already exists: plan.md");
    assert!(files::is_taken(&refused));
    assert_eq!(fs::read_to_string(path.join("plan.md")).unwrap(), "# One");
    core.stop().await;
}

#[tokio::test]
async fn a_text_that_is_not_all_utf_8_says_so_and_is_fetched_as_it_is() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    // The sign itself is a letter like another: a file that holds it is read whole.
    for (there, shown, is_lossy) in [
        (&b"caf\xe9\n"[..], "caf\u{fffd}\n", true),
        // The same with nothing after it, where it looks like a letter that was cut.
        (b"caf\xe9", "caf\u{fffd}", true),
        ("caf\u{e9} \u{fffd}\n".as_bytes(), "caf\u{e9} \u{fffd}\n", false),
    ] {
        fs::write(path.join("menu.txt"), there).unwrap();
        let read = core.ask::<files::Read>(json!({ "threadId": id, "path": "menu.txt" })).await;
        let Content::Text { text, lossy, url, .. } = read.content else { panic!("{read:?}") };
        assert_eq!((&*text, lossy, url.is_some()), (shown, is_lossy, is_lossy));
        if let Some(url) = url {
            assert_eq!(head(&core.url, &url, "content-length"), there.len().to_string(), "the bytes, not the text");
        }
    }
    // One that is cut is fetched whole too.
    fs::write(path.join("long.log"), "x".repeat((2 << 20) + 9)).unwrap();
    let read = core.ask::<files::Read>(json!({ "threadId": id, "path": "long.log" })).await;
    let Content::Text { truncated: true, lossy: false, url: Some(url), .. } = read.content else { panic!() };
    assert_eq!(head(&core.url, &url, "content-length"), ((2 << 20) + 9).to_string());
    core.stop().await;
}

#[tokio::test]
async fn an_address_is_for_one_file_as_it_was() {
    let folder = Folder::new();
    let path = repository(&folder);
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let name = "a'b(c) café!.bin";
    write(&path, name, b"\x000123456789");
    let read = async |file: &str| {
        let read = core.ask::<files::Read>(json!({ "threadId": id, "path": file })).await;
        let FileContent { content: Content::Binary(given) | Content::Audio(given), .. } = read else {
            panic!("{read:?}")
        };
        given.url
    };
    let url = read(name).await;
    let saved = "attachment; filename*=UTF-8''a%27b%28c%29%20caf%C3%A9%21.bin";
    assert_eq!(head(&core.url, &url, "content-disposition"), saved);
    assert_eq!(head(&core.url, &url, "accept-ranges"), "bytes");
    assert_eq!(fetch(&core.url, &url, "Range: bytes=3-5\r\n"), ("206".into(), "234".into()));
    assert_eq!(fetch(&core.url, "/file/nobody", ""), ("404".into(), "unknown or expired ticket".into()));
    write(&path, "silence.mp3", b"");
    let silence = read("silence.mp3").await;
    assert_eq!(fetch(&core.url, &silence, "Range: bytes=0-\r\n").0, "416", "a player asks for all of it this way");
    assert_eq!(fetch(&core.url, &silence, "").0, "200");

    write(&path, name, b"\x00another");
    assert_eq!(fetch(&core.url, &url, "").0, "404", "whoever has it was shown another file");
    #[cfg(unix)]
    {
        let url = read(name).await;
        fs::remove_file(path.join(name)).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(path.join(name)).status().unwrap().success());
        assert_eq!(fetch(&core.url, &url, "").0, "404", "it waits for no writer");
    }
    core.stop().await;
}
