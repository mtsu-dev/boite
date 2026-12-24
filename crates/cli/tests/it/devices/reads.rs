//! What a device that was let in reads of this machine.

use super::Phone;
use crate::core::{Core, Folder, git, write};
use api::{
    Method, Problem, browser, code,
    devices::{Pair, PairParams, Role},
    files, git as repository,
    projects::{self, Added},
    settings,
};
use client::Client;
use serde_json::{Value, json};
use std::{fs, path::Path};

pub async fn let_in(core: &Core) -> Client {
    let_in_as(core, Role::Device).await
}

async fn let_in_as(core: &Core, role: Role) -> Client {
    let link = core.call::<Pair>(PairParams { role }).await;
    Client::open(&core.url, &Phone::new().offer(&link.grant)).await.unwrap().0
}

async fn ask<M: Method>(phone: &Client, params: Value) -> Result<M::Answer, Problem> {
    phone.call::<M>(&serde_json::from_value(params).unwrap()).await
}

/// Why the device does not get it.
async fn kept<M: Method>(phone: &Client, params: Value) -> String {
    let refused = ask::<M>(phone, params.clone()).await.err();
    let refused = refused.unwrap_or_else(|| panic!("{} {params} was not refused", M::NAME));
    assert_eq!(refused.code, code::REFUSED, "{}", refused.message);
    refused.message
}

#[tokio::test]
async fn a_device_reads_the_work_of_a_conversation_and_no_key_in_it() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let project = folder.path().join("project");
    git(&project, &["init", "-q"]);
    for (name, text) in [
        ("a.txt", "one\n"),
        ("deploy.pem", "no key, and long enough to be known again\n"),
        ("drafts/e.txt", "a draft, and long enough to be known again\n"),
    ] {
        write(&project, name, text);
    }
    git(&project, &["add", "."]);
    git(&project, &["commit", "-qm", "first"]);
    // A key that became a note is still a key in the last commit.
    git(&project, &["mv", "deploy.pem", "notes.txt"]);
    for name in [".env", ".env.example", ".ssh/config", "server.key"] {
        write(&project, name, "token\n");
    }
    write(&project, "a.txt", "two\n");
    write(folder.path(), "beside.txt", "of somebody else\n");
    #[cfg(unix)]
    {
        // Its folder leads nowhere now, so nobody can say what the file was.
        git(&project, &["mv", "drafts/e.txt", "e.txt"]);
        let _ = fs::remove_dir_all(project.join("drafts"));
        std::os::unix::fs::symlink(project.join("nowhere"), project.join("drafts")).unwrap();
    }
    let thread = core.thread(&folder).await.id;
    let phone = let_in(&core).await;

    let of = |path: &str| json!({ "threadId": thread, "path": path });
    let diff = ask::<repository::Diff>(&phone, of("a.txt")).await.unwrap();
    assert_eq!((diff.old_text.as_deref(), diff.new_text.as_deref()), (Some("one\n"), Some("two\n")));
    ask::<repository::Status>(&phone, json!({ "threadId": thread })).await.unwrap();
    for path in ["a.txt", ".env.example", "notes.txt"] {
        ask::<files::Read>(&phone, of(path)).await.unwrap();
    }
    for path in [".env", ".ssh/config", "server.key", ".git/config"] {
        let why = kept::<files::Read>(&phone, of(path)).await;
        assert!(why.starts_with("a paired device does not read credential files"), "{why}");
        ask::<files::Read>(&core.client, of(path)).await.expect("the owner does");
    }
    for keys in [".git", ".ssh"] {
        assert!(kept::<files::List>(&phone, of(keys)).await.contains("credential files"));
    }
    let renamed = json!({ "threadId": thread, "path": "notes.txt", "oldPath": "deploy.pem" });
    for asked in [of("notes.txt"), renamed, of(".env")] {
        let why = kept::<repository::Diff>(&phone, asked).await;
        assert!(why.contains("credential files"), "{why}");
    }
    #[cfg(unix)]
    for asked in [of("e.txt"), json!({ "threadId": thread, "path": "e.txt", "oldPath": "drafts/e.txt" })] {
        let why = kept::<repository::Diff>(&phone, asked.clone()).await;
        assert!(why.contains("outside the thread's working directory"), "{why}");
        ask::<repository::Diff>(&core.client, asked).await.expect("the owner does");
    }
    let elsewhere = "leaves the thread's working directory";
    assert!(kept::<files::Read>(&phone, of("../beside.txt")).await.contains(elsewhere));
    assert!(kept::<repository::Diff>(&phone, of("../beside.txt")).await.contains(elsewhere));
    let earlier = json!({ "threadId": thread, "path": "a.txt", "ref": "HEAD~1" });
    let why = "git.diff: paired devices compare the working tree with HEAD only";
    assert_eq!(kept::<repository::Diff>(&phone, earlier).await, why);
    assert_eq!(
        kept::<files::Write>(&phone, json!({ "threadId": thread, "path": "a.txt", "text": "" })).await,
        "files.write is for the owner only"
    );
    core.stop().await;
}

#[tokio::test]
async fn a_device_adds_a_folder_of_work_and_none_that_holds_a_login() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let home = folder.home();
    for name in ["work/app", ".config/gh", ".worktrees/app", "keys/.aws/app"] {
        fs::create_dir_all(home.join(name)).unwrap();
    }
    fs::create_dir_all(folder.data().join("inside")).unwrap();
    let phone = let_in(&core).await;

    for (path, why) in [
        (folder.data().join("inside"), "a paired device does not add boite's data folder"),
        (home.clone(), "a paired device does not add the home folder"),
        (home.parent().unwrap().into(), "a paired device does not add the home folder"),
        (home.ancestors().last().unwrap().into(), "a paired device does not add the home folder"),
        (home.join(".config/gh"), "a paired device does not add a folder that holds keys or tokens"),
        (home.join(".config"), "a paired device does not add a folder that holds keys or tokens"),
        (home.join("keys/.aws/app"), "a paired device does not add a folder that holds keys or tokens"),
    ] {
        let refused = ask::<projects::Add>(&phone, json!({ "path": path })).await.unwrap_err();
        assert!(refused.message.starts_with(why), "{}: {}", path.display(), refused.message);
        let data = refused.data.unwrap();
        assert_eq!((&data["field"], &data["reason"]), (&json!("path"), &json!("device-kept")));
    }
    for name in ["work/app", ".worktrees/app"] {
        let path = home.join(name).to_string_lossy().into_owned();
        ask::<projects::Add>(&phone, json!({ "path": path })).await.unwrap();
        core.hear::<Added>(|added| Path::new(&added.0.path).ends_with(name)).await;
    }
    let refused = ask::<settings::Set>(&phone, json!({ "listenOnLan": true })).await.unwrap_err();
    assert_eq!(refused.message, "settings.set is for the owner only");
    core.stop().await;
}

/// No tab is open, which is all that keeps either of them from it.
#[tokio::test]
async fn another_computer_of_the_owner_changes_who_a_tab_is_as_this_one_does() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let laptop = let_in_as(&core, Role::Owner).await;
    let thread = core.thread(&folder).await.id;
    let switch = json!({ "threadId": thread, "action": { "kind": "profile-switch", "profile": "default" } });
    let here = kept::<browser::Command>(&core.client, switch.clone()).await;
    assert_eq!(kept::<browser::Command>(&laptop, switch).await, here);
    core.stop().await;
}
