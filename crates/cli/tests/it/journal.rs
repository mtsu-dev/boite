//! The journal and the keys as a core finds them: held by another program, as one that looks into them or copies them may,
//! damaged, or copied without their log.

use crate::core::{Core, Folder};
use api::{
    announcements::List,
    code, messages,
    settings::Set,
    threads::{Get, Update},
    turns::TurnStatus,
};
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant},
};
use tokio::time::sleep_until;

#[tokio::test]
async fn a_turn_outlasts_a_program_that_holds_the_journal() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let words = (0..60).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");
    let turn = core.prompt(thread, &format!("/slow 20\n{words}")).await;
    core.hear::<messages::Delta>(|delta| delta.text.contains("w9 ")).await;

    let journal = folder.journal();
    journal.execute_batch("BEGIN IMMEDIATE").unwrap();
    let held = Instant::now();
    // Longer than whoever asks for a change waits, and than what the turn had left to say.
    let lets_go = (held + Duration::from_secs(13)).into();
    let refused = core.refused::<Update>(json!({ "threadId": thread, "title": "Too soon" })).await;
    assert_eq!(refused.code, code::UNAVAILABLE, "{}", refused.message);
    assert!(held.elapsed() < Duration::from_secs(12), "told after {:?}", held.elapsed());
    let asked = Instant::now();
    core.ask::<Get>(json!({ "threadId": thread })).await;
    assert!(asked.elapsed() < Duration::from_secs(1), "what is only read waited {:?}", asked.elapsed());
    sleep_until(lets_go).await;
    journal.execute_batch("ROLLBACK").unwrap();

    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    assert_eq!(core.last_words(thread).await, words, "every word, once");
    assert_eq!(core.change(thread, json!({ "title": "In time" })).await.title, "In time");
    core.stop().await;
}

#[tokio::test]
async fn a_document_that_nobody_can_read_keeps_no_core_from_starting() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.ask::<Set>(json!({ "muteAgents": false })).await;
    core.stop().await;

    let torn: [(&str, &[u8]); 3] = [("settings", b"{corrompu"), ("holds", b"{\"wrong\": tru"), ("group", b"[\xff\xfe")];
    let journal = folder.journal();
    let put =
        "INSERT INTO documents VALUES (?1, CAST(?2 AS TEXT)) ON CONFLICT (id) DO UPDATE SET data = CAST(?2 AS TEXT)";
    for (id, was) in torn {
        journal.execute(put, (id, was)).unwrap();
    }
    // What a start or a list looks for among the documents of everything.
    for name in ["copying", "removed", "left", "talk", "child", "model", "templates", "rewound", "changing"] {
        journal.execute(put, (format!("{name}/{thread}"), b"{corrompu")).unwrap();
    }
    for name in ["paused", "providers", "projects", "categories", "removedAccounts", "announcements", "mochis"] {
        journal.execute(put, (name, b"{corrompu")).unwrap();
    }
    drop(journal);

    let core = Core::start(&folder).await;
    assert_eq!(core.row(thread).await.id, thread, "its conversations are there");
    let set = core.ask::<Set>(json!({ "muteAgents": true })).await;
    assert!(set.mute_agents, "{set:?}");
    let kept = fs::read_dir(folder.data().join("unreadable")).unwrap().flatten().map(|file| file.path());
    let kept: Vec<_> =
        kept.filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("settings-")).collect();
    assert_eq!(kept.iter().map(|path| fs::read(path).unwrap()).collect::<Vec<_>>(), [b"{corrompu"]);
    let told = json!(core.ask::<List>(json!({})).await).to_string();
    let place = json!(folder.data().join("unreadable")).to_string();
    assert!(told.contains("local:unreadable-") && told.contains(place.trim_matches('"')), "{told}");
    core.stop().await;
}
