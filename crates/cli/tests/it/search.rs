//! Finding what was said.

use crate::core::{Core, Folder};
use api::{
    ThreadId,
    messages::Role,
    search::{Found, Search, SearchParams},
    threads::{self, ThreadParams},
};
use rusqlite::params;
use std::time::{Duration, Instant};

impl Core {
    async fn find(&self, query: &str) -> Found {
        self.call::<Search>(SearchParams { query: query.into(), limit: None, include_archived: None }).await
    }

    async fn found_in(&self, query: &str) -> Vec<(ThreadId, Role)> {
        self.find(query).await.matches.iter().map(|found| (found.thread_id, found.role)).collect()
    }

    async fn with(&self, query: &str) -> Vec<ThreadId> {
        self.found_in(query).await.into_iter().map(|(thread, _)| thread).collect()
    }
}

#[tokio::test]
async fn what_was_said_is_found_and_nothing_else() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.turn(id, "the café is open\n/tool hidden").await;

    let found = core.find("cafe ope").await.matches;
    assert_eq!(found.len(), 1, "a conversation has its best message: {found:?}");
    assert_eq!(
        (&*found[0].snippet, found[0].role),
        ("the café is open", Role::Assistant),
        "the last one, as they are alike"
    );
    assert_eq!(core.found_in("hidden").await, [(id, Role::User)], "the prompt names it, the call is not searched");
    assert_eq!(core.found_in("\"cafe open\"").await, []);
    assert_eq!(core.found_in("\" * OR NEAR(").await, [], "no word of it is a command");
    core.turn(id, "Un CH\u{152}UR et sa man\u{153}uvre").await;
    for query in ["choeur", "ch\u{153}ur", "cho", "choe", "\"choeur et\"", "oeuvre", "\u{153}uvre"] {
        assert_eq!(core.found_in(query).await, [(id, Role::Assistant)], "{query}");
    }
    for nothing in ["", " \t", "\"\" .. "] {
        assert_eq!(core.found_in(nothing).await, [], "{nothing:?} looks for nothing");
    }

    core.call::<threads::Remove>(ThreadParams { thread_id: id }).await;
    assert_eq!(core.found_in("cafe").await, []);
    core.call::<api::trash::Restore>(ThreadParams { thread_id: id }).await;
    assert_eq!(core.found_in("cafe").await, [(id, Role::Assistant)]);
    core.stop().await;
}

#[tokio::test]
async fn the_middle_of_a_word_and_the_name_of_a_file_are_found() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let [inside, whole, start] = [
        core.turn(core.thread(&folder).await.id, "the preheating").await,
        core.turn(core.thread(&folder).await.id, "heat pumps").await,
        core.turn(core.thread(&folder).await.id, "an old heatwave, and the heath").await,
    ]
    .map(|turn| turn.thread_id);
    assert_eq!(core.with("heat").await, [whole, start, inside], "whole, then where it begins, then inside");
    assert_eq!(core.with("eat").await, [], "three letters only begin a word");
    assert_eq!(core.with("\"eath\"").await, [], "what is between quotes is whole");

    // What the parts of one message say, and the names of its files, are searched together.
    let id = core.thread(&folder).await.id;
    core.turn(id, "look at this").await;
    let parts = [
        r#"{"type":"text","text":"The boiler"}"#,
        r#"{"type":"file","name":"C:\\plans\\Thermostat.pdf","size":1}"#,
        r#"{"type":"image","alt":"/home/of/someone/radiator.png"}"#,
        r#"{"type":"text","text":"and the valve"}"#,
    ];
    let journal = folder.journal();
    let last = "SELECT max(seq) FROM messages WHERE thread = ?1";
    let last: i64 = journal.query_row(last, [id.to_string()], |row| row.get(0)).unwrap();
    for (place, part) in parts.iter().enumerate() {
        let add = "INSERT INTO parts (message, idx, head) VALUES (?1, ?2, ?3)";
        journal.execute(add, params![last, 100 + place as i64, part]).unwrap();
    }
    for query in ["thermostat", "radiator boiler", "valve boiler pdf", "mosta"] {
        assert_eq!(core.with(query).await, [id], "{query}");
    }
    assert_eq!(core.with("someone").await, [], "a folder is nobody's word");
    core.stop().await;
}

#[tokio::test]
async fn a_large_journal_is_searched_at_once() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let mut threads = vec![];
    for _ in 0..30 {
        threads.push(core.thread(&folder).await.id.to_string());
    }
    let mut journal = folder.journal();
    let tx = journal.transaction().unwrap();
    let head = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50000)
        INSERT INTO messages (data) SELECT json_object('id', printf('msg_%020d', i), 'threadId', ?1 ->> (i % 30), 'turnId',
            'trn_00000000000000000000', 'role', 'assistant', 'state', 'complete', 'createdAt', i) FROM n";
    tx.execute(head, [serde_json::to_string(&threads).unwrap()]).unwrap();
    let part = "INSERT INTO parts (message, idx, head) SELECT seq, 0, json_object('type', 'text', 'text',
        'common words, then word' || seq || ' ' || hex(randomblob(150))) FROM messages";
    tx.execute(part, []).unwrap();
    tx.commit().unwrap();

    // What this takes when everything says the word, in a build that is not optimised, is mostly the grading.
    let asked = [("word31234", 1, 500), ("common then", 20, 1000), ("common word4", 20, 1000), ("ommo hen", 0, 1000)];
    for (query, count, most) in asked {
        let start = Instant::now();
        assert_eq!(core.find(query).await.matches.len(), count, "{query}");
        let took = start.elapsed();
        assert!(took < Duration::from_millis(most), "{query}: {took:?}");
    }
    core.stop().await;
}
