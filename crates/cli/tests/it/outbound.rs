//! An idle agent whose outbound address changed is reopened on its next turn, resuming its session.
//! One that has a turn, background work or a server running is kept until it rests.

use crate::{
    ahead::{look, ready},
    core::{Core, Folder, script, sh, soon},
    providers::describe,
};
use api::turns::TurnStatus;
use serde_json::json;
use std::fs;

const PLAYED: &str = r#"all="$*"
case "$all" in *--max-turns*) exit 1;; *stream-json*) ;; *) exit 1;; esac
resume="new"
prev=""
for arg in "$@"; do
    if [ "$prev" = "--resume" ]; then
        resume="$arg"
        break
    fi
    prev="$arg"
done
echo "start $resume" >> "NOTES"
says() { printf '{"type":"%s","session_id":"s1",%s}\n' "$1" "$2"; }
while read -r line; do
    case "$line" in
        *'"type":"user"'*)
            uuid=${line##*'"uuid":"'}
            says command_lifecycle '"state":"started","command_uuid":"'"${uuid%%'"'*}"'"'
            says system '"subtype":"init","model":"default","permissionMode":"default"'
            if [ -f "NOTES.hold" ]; then
                echo "waiting" > "NOTES.in"
                while [ -f "NOTES.hold" ]; do sleep 0.05; done
            fi
            if [ -f "NOTES.bg" ]; then
                says system '"subtype":"background_tasks_changed","tasks":[{"task_id":"b1","task_type":"local_bash","description":"dev server"}]'
            elif [ -f "NOTES.bg-done" ]; then
                says system '"subtype":"background_tasks_changed","tasks":[]'
                rm -f "NOTES.bg-done"
            fi
            echo "answer $resume" >> "NOTES"
            says assistant '"parent_tool_use_id":null,"message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"ok"}]}'
            says result '"subtype":"success","is_error":false,"result":""'
            continue;;
    esac
    id=${line##*'"request_id":"'}
    said='{"models":[{"value":"claude-played-1","displayName":"Played 1","description":""}]}'
    printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":%s}}\n' "${id%%'"'*}" "$said"
done"#;

fn setup(folder: &Folder, initial_outbound: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let notes = folder.path().join("notes");
    let outbound = folder.path().join("outbound");
    fs::write(&outbound, initial_outbound).unwrap();
    let program = script(&folder.path().join("played"), &PLAYED.replace("NOTES", &sh(&notes)));
    let file = [json!({ "kind": "file", "value": program })];
    describe(folder, "played", json!(file), json!({ "protocol": "claude-sdk" }));
    (notes, outbound)
}

fn noted(notes: &std::path::Path) -> Vec<String> {
    fs::read_to_string(notes).unwrap_or_default().lines().map(String::from).collect()
}

#[tokio::test]
async fn reopens_idle_agent_when_outbound_address_changes() {
    let folder = Folder::new();
    let (notes, outbound) = setup(&folder, "198.18.1.2\n");
    let mut core = Core::start_with(&folder, [("BOITE_OUTBOUND_FILE", outbound.to_string_lossy().into_owned())]).await;
    let thread = core.thread_with(&folder, "played").await.id;
    // Keeping the conversation on screen keeps its agent open between turns.
    look(&core, Some(thread), false).await;

    assert_eq!(core.turn(thread, "one").await.status, TurnStatus::Done);
    assert_eq!(core.turn(thread, "two").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "answer new"]);

    // Switching outbound address reopens the idle agent on the next turn, resuming its session.
    fs::write(&outbound, "198.18.2.2\n").unwrap();
    assert_eq!(core.turn(thread, "three").await.status, TurnStatus::Done);
    assert_eq!(core.turn(thread, "four").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "answer new", "start s1", "answer s1", "answer s1"]);
    core.stop().await;
}

#[tokio::test]
async fn keeps_agent_with_background_work_until_it_rests() {
    let folder = Folder::new();
    let (notes, outbound) = setup(&folder, "198.18.1.2\n");
    let bg = folder.path().join("notes.bg");
    let bg_done = folder.path().join("notes.bg-done");
    fs::write(&bg, "").unwrap();
    let mut core = Core::start_with(&folder, [("BOITE_OUTBOUND_FILE", outbound.to_string_lossy().into_owned())]).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "played").await.id;

    assert_eq!(core.turn(thread, "start server").await.status, TurnStatus::Done);

    // Outbound changes while background work is still running: must not close the agent.
    fs::write(&outbound, "198.18.2.2\n").unwrap();
    fs::remove_file(&bg).unwrap();
    fs::write(&bg_done, "").unwrap();
    assert_eq!(core.turn(thread, "check server").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "answer new"]);

    // Even if the address moves back to the original one, background work is now done and the agent reopens.
    fs::write(&outbound, "198.18.1.2\n").unwrap();
    assert_eq!(core.turn(thread, "after server stopped").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "answer new", "start s1", "answer s1"]);
    core.stop().await;
}

#[tokio::test]
async fn keeps_running_turn_and_reopens_on_next_turn_when_outbound_changes() {
    let folder = Folder::new();
    let (notes, outbound) = setup(&folder, "198.18.1.2\n");
    let hold = folder.path().join("notes.hold");
    let entered = folder.path().join("notes.in");
    fs::write(&hold, "").unwrap();
    let mut core = Core::start_with(&folder, [("BOITE_OUTBOUND_FILE", outbound.to_string_lossy().into_owned())]).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "played").await.id;

    let running = core.prompt(thread, "long turn").await;
    soon("turn entered agent", async || entered.exists()).await;

    // Outbound changes mid-turn: the active turn finishes on the same process and latches the change at turn end.
    fs::write(&outbound, "198.18.2.2\n").unwrap();
    fs::remove_file(&hold).unwrap();
    let finished = core.finished(running.id).await;
    assert_eq!(finished.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new"]);

    // Even after moving back to the original address, the next turn reopens the idle agent, resuming its session.
    fs::write(&outbound, "198.18.1.2\n").unwrap();
    assert_eq!(core.turn(thread, "next").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "start s1", "answer s1"]);
    core.stop().await;
}

#[tokio::test]
async fn learns_late_ipv6_without_reopening_then_reopens_on_loss() {
    let folder = Folder::new();
    let (notes, outbound) = setup(&folder, "198.18.1.2\n");
    let mut core = Core::start_with(&folder, [("BOITE_OUTBOUND_FILE", outbound.to_string_lossy().into_owned())]).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "played").await.id;

    assert_eq!(core.turn(thread, "one").await.status, TurnStatus::Done);

    // Late IPv6 arrival keeps the open process and learns the new family.
    fs::write(&outbound, "198.18.1.2 2001:db8:1::2\n").unwrap();
    assert_eq!(core.turn(thread, "two").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "answer new"]);

    // Losing that learned IPv6 route later reopens the idle agent, resuming its session.
    fs::write(&outbound, "198.18.1.2\n").unwrap();
    assert_eq!(core.turn(thread, "three").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "answer new", "start s1", "answer s1"]);
    core.stop().await;
}

#[tokio::test]
async fn reopens_agent_started_ahead_when_outbound_changes() {
    let folder = Folder::new();
    let (notes, outbound) = setup(&folder, "198.18.1.2\n");
    let mut core = Core::start_with(&folder, [("BOITE_OUTBOUND_FILE", outbound.to_string_lossy().into_owned())]).await;
    let thread = core.thread_with(&folder, "played").await.id;

    look(&core, Some(thread), true).await;
    let first = ready(&folder, thread).await;
    soon("warm agent started", async || noted(&notes) == ["start new"]).await;

    fs::write(&outbound, "198.18.2.2\n").unwrap();
    assert_eq!(core.turn(thread, "hello").await.status, TurnStatus::Done);
    assert_ne!(folder.agent(), first, "stale ahead process must be replaced");
    assert_eq!(noted(&notes), ["start new", "start new", "answer new"]);
    core.stop().await;
}

#[tokio::test]
async fn reopens_adopted_agent_after_restart_and_keeps_legacy_run() {
    let folder = Folder::new();
    let (notes, outbound) = setup(&folder, "198.18.1.2\n");
    let env = || [("BOITE_OUTBOUND_FILE", outbound.to_string_lossy().into_owned())];
    let mut core = Core::start_with(&folder, env()).await;
    core.keep_agents().await;
    let thread = core.thread_with(&folder, "played").await.id;
    assert_eq!(core.turn(thread, "one").await.status, TurnStatus::Done);
    core.crash().await;

    // A run saved by an older core without `outbound` is kept on first turn and learns the current address.
    let updated = folder.journal().execute("UPDATE runs SET data = json_remove(data, '$.outbound')", []).unwrap();
    assert_eq!(updated, 1);
    fs::write(&outbound, "198.18.2.2\n").unwrap();
    let mut core = Core::start_with(&folder, env()).await;
    core.subscribe(thread).await;
    assert_eq!(core.turn(thread, "two").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "answer new"]);
    core.crash().await;

    // After another restart on a new address, the adopted run now has its learned outbound and reopens.
    fs::write(&outbound, "198.18.3.2\n").unwrap();
    let mut core = Core::start_with(&folder, env()).await;
    core.subscribe(thread).await;
    assert_eq!(core.turn(thread, "three").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "answer new", "answer new", "start s1", "answer s1"]);
    core.stop().await;
}

#[tokio::test]
async fn replaces_prepared_agent_when_outbound_changes() {
    let folder = Folder::new();
    let (notes, outbound) = setup(&folder, "198.18.1.2\n");
    let mut core = Core::start_with(&folder, [("BOITE_OUTBOUND_FILE", outbound.to_string_lossy().into_owned())]).await;
    let path = folder.path().join("project").to_string_lossy().into_owned();
    let project = core.call::<api::projects::Add>(api::projects::AddParams { path, name: None }).await;
    let account = match core.account("played").await {
        Some(account) => account.id,
        None => {
            let params = json!({ "providerId": "played", "label": "", "useDefaultLocation": true });
            core.ask::<api::accounts::Add>(params).await.id
        }
    };
    let choice = json!({
        "projectId": project.id,
        "providerId": "played",
        "accountId": account,
        "preparationId": "outbound-prep",
    });

    core.ask::<api::composer::Prepare>(choice.clone()).await;
    soon("prepared agent started", async || noted(&notes) == ["start new"]).await;

    fs::write(&outbound, "198.18.2.2\n").unwrap();
    let thread: api::threads::Thread = core.ask::<api::threads::Create>(choice).await.read().unwrap();
    core.subscribe(thread.id).await;
    assert_eq!(core.turn(thread.id, "hello").await.status, TurnStatus::Done);
    assert_eq!(noted(&notes), ["start new", "start new", "answer new"]);
    core.stop().await;
}
