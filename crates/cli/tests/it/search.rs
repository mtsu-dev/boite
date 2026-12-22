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
}

#[tokio::test]
async fn what_was_said_is_found_and_nothing_else() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let turn = core.prompt(id, "the café is open\n/tool hidden").await;
    core.finished(turn.id).await;

    let found = core.find("cafe ope").await.matches;
    assert_eq!(found.len(), 2, "the prompt and the answer: {found:?}");
    assert_eq!(found[0].snippet, "the café is open");
    assert_eq!(core.found_in("hidden").await, [(id, Role::User)], "the prompt names it, the call is not searched");
    assert_eq!(core.found_in("\"cafe open\"").await, []);
    assert_eq!(core.found_in("\" * OR NEAR(").await, [], "no word of it is a command");

    core.call::<threads::Remove>(ThreadParams { thread_id: id }).await;
    assert_eq!(core.found_in("cafe").await, []);
    core.call::<api::trash::Restore>(ThreadParams { thread_id: id }).await;
    assert_eq!(core.found_in("cafe").await.len(), 2);
    core.stop().await;
}

#[tokio::test]
async fn a_large_journal_is_searched_at_once() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let mut journal = folder.journal();
    let tx = journal.transaction().unwrap();
    let head = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50000)
        INSERT INTO messages (data) SELECT json_object('id', printf('msg_%020d', i), 'threadId', ?1, 'turnId',
            'trn_00000000000000000000', 'role', 'assistant', 'state', 'complete', 'createdAt', i) FROM n";
    tx.execute(head, params![id.to_string()]).unwrap();
    let part = "INSERT INTO parts (message, idx, head) SELECT seq, 0, json_object('type', 'text', 'text',
        'common words, then word' || seq || ' ' || hex(randomblob(150))) FROM messages";
    tx.execute(part, []).unwrap();
    tx.commit().unwrap();

    // What this takes when everything says the word, in a build that is not optimised, is mostly the grading.
    for (query, count, most) in [("word31234", 1, 50), ("common then", 20, 1000), ("common word4", 20, 1000)] {
        let start = Instant::now();
        assert_eq!(core.find(query).await.matches.len(), count, "{query}");
        let took = start.elapsed();
        assert!(took < Duration::from_millis(most), "{query}: {took:?}");
    }
    core.stop().await;
}
