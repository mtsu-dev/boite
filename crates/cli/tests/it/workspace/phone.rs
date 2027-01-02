//! What a paired device reads of the folder of a conversation: the work, and no login.

use crate::{
    core::{Core, Folder, git, repository, write},
    devices::Phone,
};
use api::{
    devices::{Pair, PairParams},
    files, git as changes,
    threads::{self, Thread},
};
use client::Client;
use serde_json::json;

#[tokio::test]
async fn a_phone_reads_the_work_and_no_key() {
    let folder = Folder::new();
    let project = repository(&folder);
    write(&project, "keys/.env", "TOKEN=1\n");
    git(&project, &["add", "."]);
    git(&project, &["commit", "-qm", "keys"]);
    git(&project, &["mv", "keys/.env", "notes.txt"]);
    for name in [".env", ".env.example", "server.pem"] {
        write(&project, name, "TOKEN=1\n");
    }
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let link = core.call::<Pair>(PairParams::default()).await;
    let (phone, ..) = Client::open(&core.url, &Phone::new().offer(&link.grant)).await.unwrap();

    let at = |path: &str| json!({ "threadId": thread, "path": path });
    let read = async |path: &str| phone.call::<files::Read>(&serde_json::from_value(at(path)).unwrap()).await;
    for path in ["src/main.rs", ".env.example"] {
        read(path).await.unwrap();
    }
    for path in [".env", "server.pem"] {
        let refused = read(path).await.unwrap_err().message;
        assert!(refused.contains("does not read credential files"), "{refused}");
        core.ask::<files::Read>(at(path)).await;
    }
    // What a renamed file held is what it was before.
    let renamed = phone.call::<changes::Diff>(&serde_json::from_value(at("notes.txt")).unwrap()).await;
    let refused = renamed.unwrap_err().message;
    assert!(refused.contains("does not read credential files"), "{refused}");

    // The drafts are in the data folder, and have the files of their own there. An incognito one is in none of them,
    // whoever started it.
    let theirs = core.incognito("echo").await;
    let mut asked = json!({ "projectId": theirs.project_id, "providerId": "echo", "accountId": theirs.account_id });
    let draft = core.ask::<threads::Create>(asked.clone()).await.read().unwrap();
    asked["incognito"] = json!(true);
    let hidden = phone.call::<threads::Create>(&serde_json::from_value(asked).unwrap()).await.unwrap().read().unwrap();
    let idea = async |draft: &Thread| {
        write(std::path::Path::new(&draft.cwd), "idea.txt", "mine\n");
        let own = json!({ "threadId": draft.id, "path": "idea.txt" });
        phone.call::<files::Read>(&serde_json::from_value(own).unwrap()).await.map_err(|refused| refused.message)
    };
    idea(&draft).await.unwrap();
    let refused = idea(&hidden).await.unwrap_err();
    assert!(
        refused.starts_with("a paired device reads only inside the thread's project or its worktrees, not "),
        "{refused}"
    );
    assert_eq!(idea(&theirs).await.unwrap_err(), format!("unknown thread {}", theirs.id));
    core.stop().await;
}
