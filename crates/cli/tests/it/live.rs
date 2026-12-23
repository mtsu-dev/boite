//! What a person changes of a conversation while its turn runs, and an agent that needs another start.

use crate::{
    codex::Set,
    core::{Core, Folder},
    stage::Say,
};
use api::{
    messages::Decision,
    permissions,
    threads::PermissionMode,
    turns::{Began, TurnStatus},
};
use serde_json::json;
use std::fs;

#[tokio::test]
async fn a_running_turn_takes_what_the_person_changes() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.change(thread.id, json!({ "effort": "low" })).await;
    let turn = core.prompt(thread.id, "/allow ls").await;
    let asked = core.hear::<permissions::Requested>(|_| true).await.0;
    let waits = core.prompt(thread.id, "next").await;
    core.change(thread.id, json!({ "effort": "high" })).await;
    let thread = core.change(thread.id, json!({ "permissionMode": "yolo" })).await;
    let answered = core.hear::<permissions::Resolved>(|given| given.request_id == asked.id).await;
    assert_eq!((answered.decision, answered.unanswered), (Decision::Allow, None), "the mode answers it");

    let ended = core.finished(turn.id).await;
    let on = ended.execution;
    assert_eq!((ended.status, on.permission_mode), (TurnStatus::Done, PermissionMode::Yolo));
    assert_eq!((on.effort.as_deref(), on.selection_version), (Some("high"), thread.selection_version));
    assert_eq!(on.started_on, Some(Began { effort: Some("low".into()), speed: None }));
    let next = core.finished(waits.id).await.execution;
    assert_eq!((next.effort.as_deref(), next.permission_mode), (Some("low"), PermissionMode::Yolo));
    core.stop().await;
}

#[tokio::test]
async fn a_turn_starts_anew_for_a_mode_its_agent_settles_first() {
    let script = [vec![Say::Text("One "), Say::Hold], vec![Say::Text("Two.")]];
    let Some(set) = Set::open(script).await else { return };
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    let turn = core.prompt(thread.id, "count").await;
    core.writes().await;
    let process = set.folder.agent();
    core.change(thread.id, json!({ "permissionMode": "bypassPermissions" })).await;
    let ended = core.finished(turn.id).await;
    assert_eq!((ended.status, ended.execution.permission_mode), (TurnStatus::Done, PermissionMode::BypassPermissions));
    assert_eq!((core.last_words(thread.id).await, set.folder.agent()), ("Two.".into(), process));
    let heard = set.stage.heard();
    assert!(heard.contains("The user set permission mode to bypassPermissions. Resume where you stopped"), "{heard}");
    assert!(heard.contains(r"Request for reference:\n") && heard.contains("count"), "{heard}");
    core.stop().await;
}

/// Two of them can bring its journal up to date at once, and the second one leaves.
#[cfg(unix)]
#[tokio::test]
async fn a_codex_that_cannot_open_its_journal_is_started_again() {
    use std::os::unix::fs::PermissionsExt;

    let Some(set) = Set::open([vec![Say::Text("Here.")]]).await else { return };
    let codex = crate::stage::installed("codex").unwrap();
    let (mine, tries) = (set.folder.path().join("bin/codex"), set.folder.path().join("tries"));
    let script = format!(
        "#!/bin/sh\n\
         case \"$*\" in *app-server*) ;; *) exec {codex:?} \"$@\" ;; esac\n\
         echo x >> {tries:?}\n\
         [ \"$(wc -l < {tries:?})\" -gt 2 ] && exec {codex:?} \"$@\"\n\
         echo 'Error: Failed to initialize SQLite state runtime' >&2\n\
         exit 1\n"
    );
    drop(fs::remove_file(&mine));
    fs::write(&mine, script).unwrap();
    fs::set_permissions(&mine, fs::Permissions::from_mode(0o755)).unwrap();
    let mut core = set.core().await;
    let thread = core.thread_with(&set.folder, "codex").await;
    let ended = core.turn(thread.id, "are you there").await;
    assert_eq!((ended.status, ended.error), (TurnStatus::Done, None));
    assert_eq!(core.last_words(thread.id).await, "Here.");
    core.stop().await;
}
