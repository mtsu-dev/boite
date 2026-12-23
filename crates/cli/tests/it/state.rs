//! What the user sees in the app, told on the command line.

use crate::{
    commands::boite,
    core::{Core, Folder, holds},
};
use api::ThreadId;
use serde_json::{Value, json};

/// What `boite state` answers whoever sits at this machine.
fn state(folder: &Folder, page: &str) -> Value {
    serde_json::from_str(&boite(folder, &["state", page, "--json"]).unwrap()).unwrap()
}

#[tokio::test]
async fn what_waits_for_the_user_is_told_with_whom_it_is_under() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (asks, fails, quiet) =
        (core.thread(&folder).await.id, core.thread(&folder).await.id, core.thread(&folder).await.id);
    core.turn(quiet, "nothing to see").await;
    core.prompt(asks, "/ask which one?").await;
    core.hear::<api::questions::Asked>(|asked| asked.0.thread_id == asks).await;
    core.unsubscribe(fails).await;
    core.turn(fails, "/fail for good").await;

    let rows = state(&folder, "inbox");
    let row = |thread: ThreadId| {
        let rows = rows["inbox"].as_array().unwrap();
        rows.iter()
            .find(|row| row["threadId"] == json!(thread))
            .map(|row| (row["kind"].clone(), row["section"].clone()))
    };
    assert_eq!(row(asks), Some((json!("question"), json!("needs"))), "{rows}");
    assert_eq!(row(fails), Some((json!("failed"), json!("needs"))), "{rows}");
    assert_eq!(row(quiet), None, "the end of a turn is not news by itself: {rows}");

    // An agent is told the same of its own machine, in words.
    let told = core.answer(quiet, "/run boite state\n/run boite state inbox\n/run boite state version").await;
    let version = format!("version: {}", env!("CARGO_PKG_VERSION"));
    let asking = format!("{asks} needs you: question");
    holds(
        &told,
        &[&version, "inbox on this machine: 2 need the user, 0 updates", "route: direct, no gateway", &asking],
    );
    core.stop().await;
}

#[tokio::test]
async fn each_page_of_the_state_can_be_asked_for() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    for page in ["limits", "machines", "updates", "inbox", "tasks", "version", "route"] {
        let said = state(&folder, page);
        assert_eq!(said["domain"], page, "{said}");
        assert!(!said[page].is_null(), "{said}");
    }
    let summary = state(&folder, "summary");
    assert_eq!(summary["summary"]["machines"], json!({ "answeredSinceStart": 0, "totalPeers": 0, "devices": 0 }));
    holds(&boite(&folder, &["state", "machines"]).unwrap(), &["machine \"this machine\": this machine, online"]);
    holds(&boite(&folder, &["state", "elsewhere"]).unwrap_err(), &["usage: boite state"]);
    core.stop().await;
}
