//! Files that do not go with a prompt, and why.

use super::{append, begin, given, inside, text};
use crate::{
    core::{Core, Folder},
    workspace::head,
};
use api::{
    ById,
    attachments::{Begin, BeginParams, Cancel, PIECE, Read, Upload, UploadParams},
    code,
    messages::Role,
    threads::{self, ThreadParams},
    turns,
};
use serde_json::json;
use std::{
    fs::{self, File},
    io::Read as _,
};
use tokio::task::spawn_blocking;

#[tokio::test]
async fn a_file_that_did_not_come_says_whether_to_send_it_again() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    // One that was sent ahead, and that somebody took away.
    let id = core.call::<Upload>(UploadParams { attachment: text("plan.txt", "the plan") }).await.id;
    let empty = json!({ "kind": "file", "mimeType": "text/plain", "data": "", "name": "plan.txt" });
    let start = json!({ "threadId": thread, "prompt": "Look.", "attachments": [empty], "attachmentIds": [id] });
    core.ask::<turns::Start>(start.clone()).await;
    core.hear::<turns::Finished>(|_| true).await;
    fs::remove_dir_all(folder.data().join("files").join(&id)).unwrap();
    for id in [id, "0f8fad5b-d9cb-469f-a165-70867728950e".into()] {
        let mut start = start.clone();
        start["attachmentIds"] = json!([id]);
        let refused = core.refused::<turns::Start>(start).await;
        assert_eq!(
            (refused.code, &refused.data.unwrap()["reason"]),
            (code::REFUSED, &json!("attachment-upload-expired"))
        );
    }

    let mut start = start;
    start["attachmentIds"] = json!([null, null]);
    let refused = core.refused::<turns::Start>(start).await;
    assert!(refused.message.starts_with("attachment upload IDs must align with attachments"), "{refused:?}");

    let large = core.refused::<Begin>(json!({ "name": "a", "mimeType": "a/b", "bytes": (1_u64 << 53) - 1 })).await;
    assert!(large.message.contains("not enough free space"), "{large:?}");
    assert!(inside(&folder.data().join("incoming")).is_empty());

    // Nor does one that would fit alone, beside another that is on its way.
    let (free, _) = host::room(&folder.data()).unwrap();
    let most = json!({ "name": "a", "mimeType": "a/b", "bytes": free / 5 * 3 });
    let first = core.ask::<Begin>(most.clone()).await.id;
    let second = core.refused::<Begin>(most.clone()).await;
    assert!(second.message.contains("not enough free space"), "{second:?}");
    core.call::<Cancel>(ById { id: first }).await;
    core.ask::<Begin>(most).await;
    core.stop().await;
}

/// As on a disk so slow that its client waits no longer.
#[cfg(unix)]
#[tokio::test]
async fn a_file_that_is_taken_back_while_it_is_written_is_gone() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let id = core.call::<Begin>(begin(2 * PIECE)).await.id;
    let incoming = folder.data().join("incoming");
    let slow = incoming.join(&id);
    fs::remove_file(&slow).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&slow).status().unwrap().success());
    let take_back = async {
        let mut disk = spawn_blocking(move || File::open(slow)).await.unwrap().unwrap();
        core.call::<Cancel>(ById { id: id.clone() }).await;
        spawn_blocking(move || disk.read_to_end(&mut vec![])).await.unwrap().unwrap();
    };
    let piece = vec![7; PIECE];
    let (written, ()) = tokio::join!(append(&core.client, &id, 0, &piece), take_back);
    assert_eq!(written.unwrap_err(), "id: expected an active upload on this connection");
    assert!(inside(&incoming).is_empty());
    core.stop().await;
}

#[tokio::test]
async fn an_incognito_conversation_takes_what_is_in_its_messages() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let open = core.thread(&folder).await.id;
    let secret = core.incognito("echo").await.id;
    let only = |problem: api::Problem| (problem.code, problem.data.unwrap()["inlineOnly"].clone());
    let named = |thread| json!(BeginParams { thread_id: Some(thread), ..begin(3) });
    core.ask::<Begin>(named(open)).await;
    assert_eq!(only(core.refused::<Begin>(named(secret)).await), (code::REFUSED, json!("incognito")));
    // Not with what was sent for another one either.
    let id = core.call::<Begin>(begin(3)).await.id;
    let film = append(&core.client, &id, 0, b"abc").await.unwrap().file.unwrap();
    let start = json!({ "threadId": secret, "prompt": "Look.", "attachments": [film] });
    assert_eq!(only(core.refused::<turns::Start>(start).await), (code::REFUSED, json!("incognito")));

    core.attach(secret, vec![text("plan.txt", "the plan")], vec![]).await;
    let path = given(&core.last_words(secret).await);
    assert_eq!(fs::read_to_string(&path).unwrap(), "the plan");
    // Nor does a browser keep what it was shown.
    let said = core.said_by(Role::User, secret).await[0];
    let ask = json!({ "threadId": secret, "messageId": said, "partIndex": 1, "ticket": true });
    let url = core.ask::<Read>(ask).await.url.unwrap();
    assert_eq!(head(&core.url, &url, "cache-control"), "no-store");
    core.call::<threads::Remove>(ThreadParams { thread_id: secret }).await;
    core.stop().await;
}
