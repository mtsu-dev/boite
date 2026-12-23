//! A turn fails in a folder that is gone. Windows keeps the folder that a process works in.

use super::after::nth;
use crate::core::{Core, Folder, soon};
use api::{
    questions::Asked,
    turns::{Operation, TurnStatus},
    worktrees::RecoverFolder,
};
use serde_json::json;
use std::{fs, path::Path};

#[tokio::test]
async fn an_error_in_a_folder_that_is_gone_waits_for_a_person() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let row = core.thread(&folder).await;
    let turn = core.prompt(row.id, "/ask Go on?\n/fail spawn ENOENT").await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    let (here, away) = (Path::new(&row.cwd), folder.path().join("away"));
    fs::rename(here, &away).unwrap();
    core.reply(&asked, "yes").await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Error);
    soon("it says that the folder is gone", async || {
        let now = core.row(row.id).await;
        now.folder_gone.is_some() && now.retry.is_none()
    })
    .await;
    let detail = core.row(row.id).await.recovery.unwrap().detail;
    assert_eq!(detail.as_deref(), Some("the working directory is unavailable"));

    fs::rename(&away, here).unwrap();
    core.ask::<RecoverFolder>(json!({ "threadId": row.id, "action": "check" })).await;
    let (again, told, _) = nth(&core, row.id, 2).await;
    assert_eq!(again.execution.operation, Some(Operation::Resume));
    assert!(told.starts_with("Continue the current task from where it stopped."), "{told}");
    core.stop().await;
}
