//! Whoever waits for something at a first start gets it, whatever else is slow, damaged or full.

use super::{
    Before,
    kept::a_mochi,
    next::{MINUTE, all_here, is_whole, long, refused, to_come, until},
};
use crate::{
    core::{Core, Folder, PATIENCE, soon, words},
    devices::Phone,
    providers::describe,
};
use api::{
    Empty, Time,
    announcements::{self, State},
    group,
    providers::{self, Probed},
    settings, team,
    turns::TurnStatus,
};
use rusqlite::params;
use serde_json::json;
use std::fs;
use tokio::{join, time::timeout};

/// A disk that has no room for what nobody waits for.
fn nearly_full() -> [(&'static str, String); 1] {
    [("BOITE_SPARE_DISK", u64::MAX.to_string())]
}

/// One can take minutes to come. Whoever opened it goes on with everything else in the same window.
#[tokio::test]
async fn one_that_is_to_come_holds_up_nothing_else() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let threads = long(&before, 2, 3);
    before.left();
    let core = Core::start_with(&folder, nearly_full()).await;
    // Nothing comes in while another program holds the journal.
    let other = folder.journal();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let goes_on = async {
        core.call::<settings::Get>(Empty {}).await;
        assert_eq!((core.threads().await.len(), to_come(&folder)), (2, 2));
        other.execute_batch("ROLLBACK").unwrap();
    };
    let both = async { join!(is_whole(&core, threads[1], 1, 3), goes_on) };
    timeout(PATIENCE, both).await.expect("what else its client asked for was answered first");
    assert_eq!(to_come(&folder), 1);
    core.stop().await;
}

/// Where Boite updates itself it has half a minute, however much was ever said.
#[tokio::test]
async fn it_serves_with_the_list_and_what_is_under_way() {
    const WORDS: i64 = 10;
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let threads = long(&before, 6, WORDS);
    let (parent, child, opened) = (threads[1], threads[2], threads[5]);
    before.set(child, &format!("parent_thread_id = '{parent}'"));
    let sql = "INSERT INTO delegated_agents VALUES (?1, ?2, 'default', 'build it')";
    before.db.execute(sql, [child, parent].map(|id| id.to_string())).unwrap();
    let busy = before.thread(7, 5);
    before.turn(busy, 1000, "queued", "what waited");
    before.left();

    let core = Core::start_with(&folder, nearly_full()).await;
    let count = |sql: &str| folder.journal().query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT count(DISTINCT thread) FROM turns"), 1, "the others come with the words");
    assert_eq!(core.threads().await.len(), 7);
    soon("it goes on", async || count("SELECT count(*) FROM turns WHERE status = 'done'") == 1).await;
    let said = core.last_words(busy).await;
    // It may begin before the test says how the answers are to be.
    assert!(said.trim_end().ends_with("what waited"), "{said}");
    assert_eq!(to_come(&folder), 6, "nothing else is written on such a disk");

    is_whole(&core, opened, 5, WORDS as usize).await;
    let team = core.ask::<team::Get>(json!({ "threadId": parent })).await;
    let [agent] = &team.agents[..] else { panic!("one works for it: {:?}", team.agents) };
    let last = agent.last_turn.as_ref().map(|turn| turn.id.to_string());
    assert_eq!((&*agent.task, last), ("build it", Some(format!("trn_{:020}", 3 * WORDS))));
    assert_eq!(to_come(&folder), 4, "what was asked for came all the same");
    core.stop().await;

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    for (at, thread) in threads.iter().enumerate() {
        is_whole(&core, *thread, at, WORDS as usize).await;
    }
    core.stop().await;
}

/// In Activity, where it goes when it is dismissed, or once there is room and all is here.
#[tokio::test]
async fn a_person_is_told_that_the_disk_makes_conversations_wait() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    long(&before, 3, 5);
    before.left();
    let seen = |state: State| {
        let items = state.items.into_iter().map(|told| (told.item.text["en"].title.clone(), told.read));
        items.collect::<Vec<_>>()
    };
    let core = Core::start_with(&folder, nearly_full()).await;
    let news = async || seen(core.ask::<announcements::List>(json!({})).await);
    soon("it is told", async || !news().await.is_empty()).await;
    assert_eq!(news().await, [("The disk is nearly full".into(), false)]);
    let read = core.ask::<announcements::MarkRead>(json!({ "ids": ["local:conversations-need-room"] })).await;
    assert_eq!(seen(read), [("The disk is nearly full".into(), true)]);
    core.stop().await;

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(seen(core.ask::<announcements::List>(json!({})).await), []);
    core.stop().await;
}

/// What was spent there in conversations that are gone is a detail beside what was said in the others.
#[tokio::test]
async fn what_cannot_be_counted_holds_up_no_conversation() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let threads = long(&before, 3, 5);
    let usage = json!({ "inputTokens": 1, "outputTokens": 1, "cacheReadTokens": 0, "cacheWriteTokens": 0,
        "costUsdEquivalent": null });
    let sql = "INSERT INTO removed_turn_usage VALUES (5, 'echo', NULL, ?1, 0)";
    before.db.execute(sql, [usage.to_string()]).unwrap();
    before.left();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.stop().await;
    // As a start that is cut leaves it once it served, on a disk that has no room for that any more.
    let cut = "UPDATE documents SET data = '0' WHERE id LIKE 'imported:thr%';
        DELETE FROM documents WHERE id IN ('imported', 'imported:spent');
        CREATE TRIGGER full BEFORE INSERT ON turns WHEN new.data ->> 'threadId' IS NULL
          BEGIN SELECT RAISE(ABORT, 'full'); END";
    folder.journal().execute_batch(cut).unwrap();

    let core = Core::start(&folder).await;
    for (at, thread) in threads.iter().enumerate() {
        timeout(PATIENCE, is_whole(&core, *thread, at, 5)).await.expect("nobody waits for ever");
    }
    core.stop().await;
    folder.journal().execute_batch("DROP TRIGGER full").unwrap();
    let core = Core::start(&folder).await;
    all_here(&folder).await;
    core.stop().await;
}

/// It is on a disk of the network, say. Here it is a file that nobody ever writes to.
#[cfg(unix)]
#[tokio::test]
async fn a_project_that_does_not_answer_holds_up_no_conversation() {
    let folder = Folder::new();
    let file = folder.path().join("project/package.json");
    assert!(std::process::Command::new("mkfifo").arg(file).status().unwrap().success());
    let before = Before::in_place(&folder);
    let threads = long(&before, 3, 5);
    before.left();
    let core = Core::start(&folder).await;
    timeout(PATIENCE, is_whole(&core, threads[2], 2, 5)).await.expect("nobody waits for ever");
    all_here(&folder).await;
    core.stop().await;
}

/// It was asked for two hours ago, and that Boite ended a minute ago.
#[tokio::test]
async fn a_prompt_that_waited_behind_long_work_is_sent() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    let cut = before.turn(thread, 1, "stopped", "long work");
    let queued = before.turn(thread, 2, "queued", "and then this");
    let sql = "UPDATE turns SET queued_at = queued_at - ?1, started_at = started_at - ?1";
    before.db.execute(sql, [120 * MINUTE]).unwrap();
    let turns = [(cut, "running"), (queued, "queued")]
        .map(|(turn, was)| json!({ "turnId": turn, "threadId": thread, "was": was }));
    before.keep("restart-handoff", &json!({ "at": Time::now(), "turns": turns }));
    before.left();
    let core = Core::start(&folder).await;
    let is_sent = |turn: &api::turns::Turn| turn.id == queued && turn.status == TurnStatus::Done;
    until(&core, thread, "it is sent", |turns| turns.iter().any(is_sent)).await;
    core.stop().await;
}

/// As a crash leaves it, or a copy that somebody took meanwhile: nothing says that it was cut.
#[tokio::test]
async fn a_turn_that_nobody_cut_is_taken_up() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let [thread, other] = [1, 2].map(|number| before.thread(number, 900 - number));
    let cut = before.turn(thread, 1, "running", "long work");
    before.turn(other, 2, "running", "more of it");
    let waited = before.turn(other, 3, "queued", "and then this");
    before.left();
    let core = Core::start(&folder).await;
    let goes_on = |turns: &[api::turns::Turn]| turns.len() == 2 && turns[1].status == TurnStatus::Done;
    assert_eq!(until(&core, thread, "it goes on", goes_on).await[0].id, cut);
    let said = core.messages(thread).await.iter().map(|said| words(&said.parts)).collect::<String>();
    assert!(said.contains("Verify interrupted commands and resume where you stopped."), "{said}");
    // Where a prompt waited, that is what the conversation goes on with.
    assert_eq!(until(&core, other, "so does the other", goes_on).await[1].id, waited);
    core.stop().await;
}

/// It has no routine that is due, whose turn would tell it.
#[tokio::test]
async fn a_mochi_is_told_what_waited_for_it() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let own = before.thread(1, 900);
    a_mochi(&before, own);
    before.left();
    let core = Core::start(&folder).await;
    let told =
        async || core.messages(own).await.iter().any(|said| words(&said.parts).contains("The printer was mended."));
    soon("what waited is told", told).await;
    core.stop().await;
}

/// With a new one, this would be another machine for its devices and for the other machines, for good.
#[tokio::test]
async fn a_key_that_cannot_be_read_is_not_replaced() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let sql = "INSERT INTO sessions VALUES ('ses_00000000000000000001', ?1, 'Phone', '1', 1, 2, 'device')";
    before.db.execute(sql, params![crate::devices::hex(b"a token of a phone")]).unwrap();
    before.left();
    let (key, own) = (folder.data().join("coordination-key.pem"), Phone::new());
    fs::write(&key, "half of a key").unwrap();
    let said = refused(&folder).await;
    assert!(said.contains("coordination-key.pem cannot be read") && said.contains("pair them again"), "{said}");
    fs::write(&key, own.pem()).unwrap();
    let core = Core::start(&folder).await;
    let home = group::NameParams { name: "Home".into() };
    assert_eq!(core.call::<group::Create>(home).await.own, own.core_id());
    core.stop().await;
}

/// An agent takes seconds to list its models, and one that unpacks itself first a minute.
#[tokio::test]
async fn the_models_that_were_listed_there_are_there_at_once() {
    let folder = Folder::new();
    let boite = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    let profile = json!({ "executable": boite, "env": { "BOITE_ECHO_MODELS": "large" } });
    describe(&folder, "lister", json!([]), json!({ "profiles": { std::env::consts::OS: profile } }));
    let before = Before::in_place(&folder);
    let account = "acc_00000000000000000002";
    let sql = "INSERT INTO accounts VALUES (?1, 'lister', 'Default', NULL, 'ok', NULL, 1)";
    before.db.execute(sql, [account]).unwrap();
    let list = |id: &str| json!({ "context": "x", "models": [{ "id": id, "name": id }], "probedAt": Time::now() });
    let whose = json!(["lister", account]);
    before.keep(&format!("model-catalog:{whose}"), &list("small"));
    before.keep(&format!("model-catalog:native:{whose}"), &list("smaller"));
    before.keep(r#"model-catalog:["lister","acc_00000000000000000003"]"#, &list("of nobody"));
    before.keep(r#"model-catalog:["echo","acc_00000000000000000001"]"#, &json!({ "models": "damaged" }));
    before.left();

    let mut core = Core::start(&folder).await;
    let asked = json!({ "providerId": "lister", "accountId": account });
    let names = |models: &api::Json<Vec<providers::Model>>| {
        models.read().unwrap().into_iter().map(|model| model.id).collect::<Vec<_>>()
    };
    assert_eq!(names(&core.ask::<providers::Probe>(asked).await.models), ["small"]);
    // Behind it the agent says what it has today.
    let has_it = |event: &Probed| names(&event.models).contains(&"large".into());
    core.hear::<Probed>(has_it).await;
    core.stop().await;
}
