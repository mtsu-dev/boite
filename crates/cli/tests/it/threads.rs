//! The life of a conversation: gone back in, forked, put away, deleted and brought back.

use crate::core::{Core, Folder, soon};
use api::{
    Empty, MessageId, ProjectId, QuestionId, ThreadId, Time,
    branches::{self, ForkParams, Memory, PointParams, RewindParams},
    capabilities,
    devices::Focus,
    messages::Role,
    questions,
    rules::SomeId,
    settings,
    threads::{
        self, ArchiveParams, ArchivedParams, Changes, ChangesKind, ChangesParams, Cursor, FromPromptParams, ListPage,
        PinParams, ThreadParams, ThreadStatus,
    },
    trash,
    turns::TurnStatus,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::{select, time::sleep};

async fn keep(core: &Core, how: &str) {
    core.ask::<settings::Set>(json!({ "conversationStorage": how })).await;
}

/// Has the core look now at what was put away for long.
pub async fn hasten(core: &Core) {
    keep(core, "thirty-days").await;
}

/// As on a machine whose person turned to thirty days long ago.
pub async fn turned_long_ago(core: &Core, folder: &Folder) {
    hasten(core).await;
    folder.journal().execute("UPDATE documents SET data = '1' WHERE id = 'thirty-days'", []).unwrap();
    hasten(core).await;
}

/// Nothing is left of what was in the trash for long, which nobody is told.
pub async fn purged(folder: &Folder) {
    let left = "SELECT (SELECT count(*) FROM trash) + (SELECT count(*) FROM documents WHERE id GLOB 'leaving/*')";
    let left = || folder.journal().query_row(left, [], |row| row.get::<_, i64>(0)).unwrap();
    soon("what was deleted long ago goes", async || left() == 0).await;
}

impl Core {
    /// A prompt, and the end of its turn.
    async fn say(&mut self, thread: ThreadId, prompt: &str) {
        self.turn(thread, prompt).await;
    }

    /// The messages of one side of a conversation, by place.
    pub async fn said_by(&self, role: Role, thread: ThreadId) -> Vec<MessageId> {
        let said = self.messages(thread).await;
        said.iter().filter(|message| message.head.role == role).map(|message| message.head.id).collect()
    }

    pub async fn rewind(&self, thread_id: ThreadId, message_id: MessageId) -> branches::Rewound {
        let point = PointParams { thread_id, message_id };
        self.call::<branches::Rewind>(RewindParams { point, keep: true, images: false }).await
    }

    pub async fn unrewind(&self, thread_id: ThreadId, message_id: MessageId) -> Option<branches::Unrewound> {
        self.client.call::<branches::Unrewind>(&PointParams { thread_id, message_id }).await.ok()
    }

    async fn listed(&self) -> Vec<ThreadId> {
        let list = self.ask::<threads::List>(json!({})).await;
        serde_json::from_str::<Vec<Value>>(list.text())
            .unwrap()
            .iter()
            .map(|row| serde_json::from_value(row["id"].clone()).unwrap())
            .collect()
    }
}

#[tokio::test]
async fn a_prompt_that_is_edited_is_said_anew() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    for prompt in ["one", "two", "three"] {
        core.say(id, prompt).await;
    }
    let first = core.row(id).await.session_id;
    let prompts = core.said_by(Role::User, id).await;

    let back = core.rewind(id, prompts[1]).await;
    assert_eq!((back.prompt.as_str(), back.session), ("two", Memory::Native));
    assert_eq!(core.messages(id).await.len(), 2);
    assert_eq!(core.row(id).await.session_resume_at.as_deref(), Some("turn-1"));
    assert!(core.unrewind(id, prompts[1]).await.is_some());
    assert_eq!((core.messages(id).await.len(), core.row(id).await.session_id), (6, first.clone()));

    core.rewind(id, prompts[1]).await;
    core.say(id, "other").await;
    assert_eq!(core.last_words(id).await, "other", "its agent already knows what came before");
    assert_ne!(core.row(id).await.session_id, first, "the process that knew more is gone");
    assert!(core.unrewind(id, prompts[1]).await.is_none());

    // A turn that failed left no point to go back to, so the next agent is told.
    core.say(id, "/fail no").await;
    core.say(id, "after").await;
    let after = *core.said_by(Role::User, id).await.last().unwrap();
    assert_eq!(core.rewind(id, after).await.session, Memory::Seeded);
    core.say(id, "again").await;
    let told = core.last_words(id).await;
    assert!(told.contains("User: one\n") && told.contains("[Error: no]") && !told.contains("after\n"), "{told}");
    assert!(told.ends_with("again"), "{told}");
    core.stop().await;
}

#[tokio::test]
async fn a_fork_goes_on_from_where_it_was_taken() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.say(id, "one").await;
    core.say(id, "two").await;
    let fork = async |message_id| {
        let point = PointParams { thread_id: id, message_id };
        core.call::<branches::Fork>(ForkParams { point, worktree: false }).await.read().unwrap()
    };
    let whole = fork(core.said_by(Role::Assistant, id).await[0]).await;
    let cut = fork(core.said_by(Role::User, id).await[1]).await;

    // The agent may have named the first one by now.
    assert!(whole.title.ends_with("one (fork)"), "{}", whole.title);
    assert_eq!(whole.fork_origin.unwrap().mode, Memory::Native);
    assert_eq!(cut.fork_origin.unwrap().mode, Memory::Seeded, "the agent had not answered yet");
    assert_eq!((core.messages(whole.id).await.len(), core.messages(cut.id).await.len()), (2, 3));
    core.subscribe(whole.id).await;
    core.say(whole.id, "three").await;
    assert_eq!(core.last_words(whole.id).await, "three");
    core.say(cut.id, "three").await;
    assert!(core.last_words(cut.id).await.contains("User: two\n"));
    assert_eq!(core.messages(id).await.len(), 4, "the one it comes from is as it was");
    core.stop().await;
}

/// A card that no agent waits for, and what its conversation counts once it is there.
async fn card(core: &Core, thread: ThreadId) -> QuestionId {
    let asked = core.ask::<questions::Ask>(json!({ "threadId": thread, "text": "Which one?" })).await;
    assert_eq!(core.row(thread).await.open_questions, 1);
    asked.question_id
}

#[tokio::test]
async fn a_card_still_counts_after_the_turn_that_follows_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.say(id, "one").await;
    card(&core, id).await;
    core.say(id, "two").await;
    assert_eq!(core.ask::<questions::List>(json!({})).await.len(), 1);
    assert_eq!(core.row(id).await.open_questions, 1);
    core.stop().await;
}

#[tokio::test]
async fn nobody_answers_a_card_of_a_conversation_put_away() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.say(id, "one").await;
    let asked = card(&core, id).await;
    core.ask::<threads::Archive>(json!({ "threadId": id })).await;
    let told = core.hear::<questions::Answered>(|told| told.question_id == asked).await;
    assert!(told.answer.is_none());
    assert!(core.ask::<questions::List>(json!({})).await.is_empty());
    core.ask::<threads::Archive>(json!({ "threadId": id, "archived": false })).await;
    assert_eq!(core.row(id).await.open_questions, 0, "it does not wait again once back");
    core.stop().await;
}

/// It stands with the latest ones again, and the next conversation is proposed in its project.
#[tokio::test]
async fn a_conversation_that_is_brought_back_is_the_latest() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.say(id, "one").await;
    core.ask::<threads::Archive>(json!({ "threadId": id })).await;
    let away = core.row(id).await.archived_at.unwrap();
    core.ask::<threads::Archive>(json!({ "threadId": id, "archived": false })).await;
    assert!(core.row(id).await.updated_at >= away);
    core.stop().await;
}

#[tokio::test]
async fn a_card_goes_with_the_prompt_it_came_after() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.say(id, "one").await;
    let asked = card(&core, id).await;
    core.rewind(id, core.said_by(Role::User, id).await[0]).await;
    core.hear::<questions::Answered>(|told| told.question_id == asked).await;
    assert!(core.ask::<questions::List>(json!({})).await.is_empty());
    assert_eq!(core.row(id).await.open_questions, 0);
    core.stop().await;
}

#[tokio::test]
async fn an_agent_that_leaves_a_deleted_conversation_ends_nothing_once_it_is_back() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    core.set(json!({ "warmProcessMinutes": 0 })).await;
    let thread = core.thread(&folder).await.id;
    for wait in 0..12 {
        core.subscribe(thread).await;
        core.turn(thread, "One").await;
        // Its process ends about now.
        sleep(Duration::from_millis(wait)).await;
        core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
        core.call::<trash::Restore>(ThreadParams { thread_id: thread }).await;
        core.subscribe(thread).await;
        let turn = core.turn(thread, "Two").await;
        assert_eq!((turn.status, turn.error), (TurnStatus::Done, None), "after {wait}");
    }
    core.stop().await;
}

#[tokio::test]
async fn agents_that_work_in_deleted_conversations_are_gone_from_the_journal() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let work = "/tool x\n".repeat(300);
    let mut all = vec![];
    // So many that each waits for the journal, where the deletion of its conversation is ahead of it.
    for _ in 0..16 {
        let thread = core.thread(&folder).await.id;
        core.prompt(thread, &work).await;
        all.push(thread);
    }
    for thread in all {
        core.call::<threads::Remove>(ThreadParams { thread_id: thread }).await;
    }
    core.stop().await;
    let runs = folder.journal().query_row("SELECT count(*) FROM runs", [], |row| row.get::<_, i64>(0));
    assert_eq!(runs.unwrap(), 0, "what they wrote last brought them back");
}

#[tokio::test]
async fn a_deleted_conversation_can_come_back_for_a_while() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (id, child) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    core.stop().await;
    let adopt = "UPDATE threads SET data = json_set(data, '$.parentThreadId', ?1) WHERE id = ?2";
    folder.journal().execute(adopt, params![id.to_string(), child.to_string()]).unwrap();

    let mut core = Core::start(&folder).await;
    core.subscribe(child).await;
    let turn = core.prompt(child, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    assert!(core.client.call::<threads::Remove>(&ThreadParams { thread_id: child }).await.is_err());
    core.call::<threads::Remove>(ThreadParams { thread_id: id }).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
    let gone = core.hear::<threads::Removed>(|gone| gone.thread_id == child).await;
    assert_eq!((gone.undoable, core.listed().await), (Some(true), vec![]));
    let runs = folder.journal().query_row("SELECT count(*) FROM runs", [], |row| row.get::<_, i64>(0));
    assert_eq!(runs.unwrap(), 0, "its agent is gone too");

    let deleted = core.call::<trash::Deleted>(Empty {}).await.read().unwrap();
    assert_eq!(deleted.len(), 1);
    core.call::<trash::Restore>(ThreadParams { thread_id: id }).await;
    assert_eq!((core.listed().await.len(), core.messages(child).await.len()), (2, 2));
    core.say(child, "more").await;

    core.call::<threads::Remove>(ThreadParams { thread_id: id }).await;
    core.stop().await;
    folder.journal().execute_batch("UPDATE trash SET at = 0; UPDATE timers SET at = 0").unwrap();
    let core = Core::start(&folder).await;
    purged(&folder).await;
    let left =
        "SELECT (SELECT count(*) FROM messages) + (SELECT count(*) FROM parts) + (SELECT count(thread) FROM turns)";
    assert_eq!(folder.journal().query_row(left, [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_is_done_leaves_the_list_then_the_core() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let put_away = |archived, only_if_idle| {
        let asked = json!({ "threadId": id, "archived": archived, "onlyIfIdle": only_if_idle });
        serde_json::from_value::<ArchiveParams>(asked).unwrap()
    };
    let turn = core.prompt(id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    assert!(core.client.call::<threads::Archive>(&put_away(true, true)).await.is_err(), "it is not done yet");
    let can = core.call::<capabilities::Get>(ThreadParams { thread_id: id }).await;
    assert_eq!((can.rewind.seeded.reason, can.steering.available), (Some(capabilities::Reason::Busy), true));

    let away = core.call::<threads::Archive>(put_away(true, false)).await.read().unwrap();
    assert!(away.archived_at.is_some() && away.done_at.is_none());
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Stopped);
    let done = core.call::<threads::Archive>(put_away(true, true)).await.read().unwrap();
    assert!(done.archived_at == away.archived_at && done.done_at.is_some());
    let back = core.call::<threads::Archive>(put_away(false, false)).await.read().unwrap();
    assert!(!back.archived && back.archived_at.is_none() && back.done_at.is_none());

    core.call::<threads::Archive>(put_away(true, true)).await;
    core.stop().await;
    let long_ago = "UPDATE threads SET data = json_set(data, '$.doneAt', 1); UPDATE timers SET at = 0";
    folder.journal().execute_batch(long_ago).unwrap();
    let core = Core::start(&folder).await;
    let deleted = async || core.call::<trash::Deleted>(Empty {}).await.read().unwrap().len();
    soon("it goes to the trash", async || deleted().await == 1).await;
    core.stop().await;
}

/// A person who puts one conversation away does not wait for all that were put away before.
#[tokio::test]
async fn what_is_old_goes_by_itself() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let mut ids = vec![];
    for _ in 0..3 {
        ids.push(core.thread(&folder).await.id);
    }
    core.say(ids[0], "hello").await;
    let put_away = |id: &ThreadId| json!({ "threadId": id });
    core.ask::<threads::Remove>(put_away(&ids[0])).await;
    let journal = folder.journal();
    let count = |sql: &str| journal.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    journal.execute("UPDATE trash SET at = 0", []).unwrap();

    core.ask::<threads::Archive>(put_away(&ids[1])).await;
    core.ask::<threads::Remove>(put_away(&ids[2])).await;
    core.ask::<settings::Set>(json!({ "toolSummaries": false })).await;
    assert_eq!(count("SELECT count(*) FROM trash"), 2, "none of these did the work of another");
    assert_eq!(count("SELECT count(*) FROM timers WHERE what = '\"Tidy\"'"), 1, "it is to be looked for");
    core.stop().await;

    // A core that stopped in the middle left what was said in one that is gone.
    let halfway = "INSERT INTO documents SELECT 'leaving/' || id, '[]' FROM trash WHERE at = 0; DELETE FROM trash;
                   UPDATE timers SET at = 0";
    journal.execute_batch(halfway).unwrap();
    assert_eq!(count("SELECT count(*) FROM messages"), 2);
    let core = Core::start(&folder).await;
    purged(&folder).await;
    assert_eq!(count("SELECT (SELECT count(*) FROM messages) + (SELECT count(thread) FROM turns)"), 0);
    assert_eq!(count("SELECT count(*) FROM turns"), 1, "what it used still counts");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_somebody_writes_in_leaves_by_their_hand_alone() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let unsent =
        |ids: &[ThreadId], all| json!({ "threadId": null, "protectedThreadIds": ids, "protectAllThreads": all });
    for unsent in [unsent(&[id], false), unsent(&[], true)] {
        core.ask::<Focus>(unsent).await;
        core.say(id, "/run boite thread done --now").await;
        let why = "it stays open: the user has unsent input open on a device";
        soon("its agent is told why it stays", async || core.last_words(id).await.contains(why)).await;
    }

    let put_away = |id: ThreadId| json!({ "threadId": id, "onlyIfIdle": true });
    assert!(core.ask::<threads::Archive>(put_away(id)).await.read().unwrap().done_at.is_some(), "a person may");
    let long_ago = "UPDATE threads SET data = json_set(data, '$.doneAt', 1) WHERE data ->> 'doneAt' > 0";
    let is_deleted = |id: ThreadId| {
        let sql = "SELECT count(*) FROM trash WHERE id = ?1";
        folder.journal().query_row(sql, [id.to_string()], |row| row.get::<_, i64>(0)).unwrap() == 1
    };
    for (unsent, leaves) in [(unsent(&[id], false), false), (unsent(&[], false), true)] {
        core.ask::<Focus>(unsent).await;
        let other = core.thread(&folder).await.id;
        core.ask::<threads::Archive>(put_away(other)).await;
        folder.journal().execute(long_ago, []).unwrap();
        // The first of them leaves before the last.
        hasten(&core).await;
        soon("one that nobody writes in leaves", async || is_deleted(other)).await;
        assert_eq!(is_deleted(id), leaves);
    }
    core.stop().await;
}

/// Whoever turns to thirty days by mistake has them to see it: only then does anything leave for good.
#[tokio::test]
async fn a_choice_erases_nothing_that_day() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    keep(&core, "persistent").await;
    let [deleted, done] = [core.thread(&folder).await.id, core.thread(&folder).await.id];
    core.ask::<threads::Remove>(json!({ "threadId": deleted })).await;
    core.ask::<threads::Archive>(json!({ "threadId": done, "onlyIfIdle": true })).await;
    let long_ago = "UPDATE trash SET at = 1; UPDATE threads SET data = json_set(data, '$.doneAt', 1) WHERE done > 0";
    folder.journal().execute_batch(long_ago).unwrap();
    let trash = async || {
        let trash = core.call::<trash::Deleted>(Empty {}).await.read().unwrap();
        trash.into_iter().map(|one| (one.thread.id, one.erased_at)).collect::<HashMap<_, _>>()
    };
    assert_eq!(trash().await, HashMap::from([(deleted, None)]));

    keep(&core, "thirty-days").await;
    soon("one that is done goes to the trash", async || trash().await.contains_key(&done)).await;
    let then = trash().await[&deleted].unwrap();
    assert!(then > Time::now() + Duration::from_secs(29 * 24 * 60 * 60));

    turned_long_ago(&core, &folder).await;
    soon("the other goes for good", async || !trash().await.contains_key(&deleted)).await;
    core.stop().await;
}

/// An older app, or the machine that this one follows, may turn it by the settings that the choice took the place of.
#[tokio::test]
async fn whatever_turns_it_erases_nothing_that_day() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let set = async |change: Value| core.ask::<settings::Set>(change).await;
    set(json!({ "threadDoneRetentionDays": 0 })).await;
    let id = core.thread(&folder).await.id;
    core.ask::<threads::Remove>(json!({ "threadId": id })).await;
    folder.journal().execute("UPDATE trash SET at = 1", []).unwrap();
    set(json!({ "threadDoneRetentionDays": 3 })).await;
    let trash = core.call::<trash::Deleted>(Empty {}).await.read().unwrap();
    assert!(trash[0].erased_at.unwrap() > Time::now() + Duration::from_secs(29 * 24 * 60 * 60));
    core.stop().await;
}

#[tokio::test]
async fn a_prompt_alone_makes_a_conversation() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let base = core.thread(&folder).await;
    let asked = json!({ "project": "PROJECT", "prompt": "do it\nnow", "clientRequestId": "once" });
    let asked = || serde_json::from_value::<FromPromptParams>(asked.clone()).unwrap();
    let made = core.call::<threads::CreateFromPrompt>(asked()).await;
    let thread = made.thread.read().unwrap();
    assert_eq!((thread.title.as_str(), thread.account_id), ("do it", base.account_id));
    let again = core.call::<threads::CreateFromPrompt>(asked()).await;
    assert_eq!((again.turn.id, again.thread.read().unwrap().id), (made.turn.id, thread.id));
    core.subscribe(thread.id).await;
    soon("the first turn is over", async || core.row(thread.id).await.status == ThreadStatus::Idle).await;
    core.say(thread.id, "more").await;
    let stats = core.call::<threads::Stats>(ThreadParams { thread_id: thread.id }).await;
    assert_eq!((stats.prompts, stats.compactions), (2, 0));
    core.stop().await;
}

#[tokio::test]
async fn a_long_conversation_opens_like_a_short_one() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let (short, long) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    let fill = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
        INSERT INTO messages (data) SELECT json_object('id', printf('msg_%08d%012d', ?2, i), 'threadId', ?1,
            'turnId', 'trn_00000000000000000000', 'role', 'assistant', 'state', 'complete', 'createdAt', i) FROM n";
    let mut journal = folder.journal();
    let tx = journal.transaction().unwrap();
    tx.execute(fill, params![short.to_string(), 150]).unwrap();
    tx.execute(fill, params![long.to_string(), 6000]).unwrap();
    let text = json!({ "type": "text", "text": "word ".repeat(200) }).to_string();
    tx.execute("INSERT INTO parts (message, idx, head) SELECT seq, 0, ?1 FROM messages", [text]).unwrap();
    tx.commit().unwrap();

    let time = async |id| {
        let mut times = vec![];
        for _ in 0..15 {
            let start = Instant::now();
            assert_eq!(core.open(id).await["messages"].as_array().unwrap().len(), 120);
            times.push(start.elapsed());
        }
        times.sort();
        times[7]
    };
    let (short, long) = (time(short).await, time(long).await);
    assert!(long < short * 2 + Duration::from_millis(5), "{long:?} for 6,000 messages, {short:?} for 150");
    core.stop().await;
}

/// Gives a conversation that has one turn so many messages more, four a turn, and names the last of them.
fn lengthen(folder: &Folder, thread: ThreadId, messages: i64) -> MessageId {
    let mut journal = folder.journal();
    let tx = journal.transaction().unwrap();
    let count = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)";
    let turns = format!(
        "{count} INSERT INTO turns (id, data) SELECT printf('trn_%020d', i), json_set(data, '$.id', printf('trn_%020d', i))
         FROM n, (SELECT data FROM turns WHERE thread = ?1 LIMIT 1)"
    );
    tx.execute(&turns, params![thread.to_string(), messages / 4]).unwrap();
    let said = format!(
        "{count} INSERT INTO messages (data) SELECT json_object('id', printf('msg_%020d', i), 'threadId', ?1,
            'turnId', printf('trn_%020d', (i + 3) / 4), 'role', 'assistant', 'state', 'complete', 'createdAt', i) FROM n"
    );
    tx.execute(&said, params![thread.to_string(), messages]).unwrap();
    let parts = "INSERT INTO parts (message, idx, head) SELECT seq, 0, json_object('type', 'text', 'text',
            'number ' || (data ->> 'createdAt') || ?1) FROM messages WHERE id LIKE 'msg_00000000%'";
    tx.execute(parts, [" and many words".repeat(70)]).unwrap();
    tx.commit().unwrap();
    format!("msg_{messages:020}").parse().unwrap()
}

/// How many messages and turns are of no conversation.
fn of_nobody(folder: &Folder) -> (i64, i64) {
    let sql = "SELECT (SELECT count(*) FROM messages WHERE thread NOT IN (SELECT id FROM threads)),
                      (SELECT count(*) FROM turns WHERE thread IS NULL OR thread NOT IN (SELECT id FROM threads))";
    folder.journal().query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap()
}

/// Every other change waits for the one that holds the journal: each agent at work, and each person.
#[tokio::test]
async fn others_go_on_while_a_long_conversation_is_forked() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let long = core.thread(&folder).await.id;
    core.say(long, "one").await;
    let point = PointParams { thread_id: long, message_id: lengthen(&folder, long, 12_000) };

    let mut waits = vec![];
    let begun = Instant::now();
    let others = async {
        loop {
            sleep(Duration::from_millis(5)).await;
            let asked = Instant::now();
            // What is looked for then is not to take out what comes in.
            hasten(&core).await;
            waits.push(asked.elapsed());
        }
    };
    let fork = select! {
        fork = core.call::<branches::Fork>(ForkParams { point, worktree: false }) => fork.read().unwrap(),
        () = others => unreachable!(),
    };
    let (whole, longest) = (begun.elapsed(), waits.iter().max().copied().unwrap_or(begun.elapsed()));
    println!("a fork of 12,000 messages in {whole:?}, {} changes meanwhile, the longest in {longest:?}", waits.len());
    assert!(longest < whole / 4, "one waited {longest:?} of the {whole:?} that the fork took");

    hasten(&core).await;
    let said = |thread: ThreadId| {
        let sql =
            "SELECT head FROM parts JOIN messages ON messages.seq = message WHERE thread = ?1 ORDER BY message, idx";
        let journal = folder.journal();
        let mut rows = journal.prepare(sql).unwrap();
        rows.query_map([thread.to_string()], |row| row.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>()
    };
    purged(&folder).await;
    assert!(said(fork.id) == said(long), "all of it was said again, in its order");
    let turns = "SELECT count(*) FROM turns WHERE thread = ?1";
    let turns =
        |thread: ThreadId| folder.journal().query_row(turns, [thread.to_string()], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!((turns(fork.id), turns(long)), (3_001, 3_001));
    core.stop().await;
}

#[tokio::test]
async fn nothing_stays_of_a_fork_that_was_cut() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let long = core.thread(&folder).await.id;
    core.say(long, "one").await;
    let point = PointParams { thread_id: long, message_id: lengthen(&folder, long, 12_000) };
    let begun = async || of_nobody(&folder).0 > 0;
    select! {
        _ = core.call::<branches::Fork>(ForkParams { point, worktree: false }) => panic!("it was to be cut"),
        () = soon("some of it is said again", begun) => {}
    }
    core.crash().await;

    let core = Core::start(&folder).await;
    hasten(&core).await;
    purged(&folder).await;
    assert_eq!(of_nobody(&folder), (0, 0));
    core.stop().await;
}

/// What a client asks beside it as it starts waits behind the first page.
#[tokio::test]
async fn a_long_list_begins_with_a_short_page() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let one = core.thread(&folder).await.id;
    // Many of the same moment, so that a page ends between two of them.
    let fill = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
        INSERT INTO threads (id, data) SELECT printf('thr_%020d', i),
            json_set(data, '$.id', printf('thr_%020d', i), '$.updatedAt', i / 400) FROM n, threads WHERE id = ?1";
    folder.journal().execute(fill, [one.to_string()]).unwrap();

    let (mut pages, mut page) = (vec![], Some(ListPage::First(true)));
    while let Some(asked) = page {
        let read = core.call::<threads::ListChanges>(ChangesParams { since: None, page: Some(asked) }).await;
        pages.push(read.threads.read().unwrap().iter().map(|thread| thread.id).collect::<Vec<_>>());
        page = read.next.map(ListPage::Next);
    }
    // The later ones go on to a megabyte.
    assert_eq!((pages[0].len(), pages.len()), (256, 3));
    assert_eq!(pages.concat(), core.listed().await, "in the order of the whole list, and none of them twice");
    core.stop().await;
}

#[tokio::test]
async fn a_client_that_was_away_hears_only_what_moved() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let [still, pinned, archived] =
        [core.thread(&folder).await, core.thread(&folder).await, core.thread(&folder).await];
    let since =
        |since: Option<&Cursor>| core.call::<threads::ListChanges>(ChangesParams { since: since.cloned(), page: None });
    let listed = |changes: &Changes| changes.threads.read().unwrap().iter().map(|thread| thread.id).collect::<Vec<_>>();
    let all = since(None).await;
    assert_eq!((all.kind, &all.removed), (ChangesKind::Full, &None));
    assert!([still.id, pinned.id, archived.id].iter().all(|id| listed(&all).contains(id)));

    core.call::<threads::Pin>(PinParams { thread_id: pinned.id, pinned: Some(true) }).await;
    core.call::<threads::Archive>(ArchiveParams { thread_id: archived.id, archived: None, only_if_idle: false }).await;
    let moved = since(Some(&all.cursor)).await;
    assert_eq!(
        (moved.kind, listed(&moved), &moved.removed),
        (ChangesKind::Changes, vec![pinned.id], &Some(vec![archived.id]))
    );
    // What is put away is asked for alone.
    for (project_id, those) in
        [(None, vec![archived.id]), (archived.project_id, vec![archived.id]), (Some(ProjectId::new()), vec![])]
    {
        let away = core.call::<threads::ListArchived>(ArchivedParams { project_id }).await;
        assert_eq!(away.read().unwrap().iter().map(|thread| thread.id).collect::<Vec<_>>(), those);
    }
    let nothing = since(Some(&moved.cursor)).await;
    assert_eq!((listed(&nothing), &nothing.removed), (vec![], &Some(vec![])));
    // A place in another journal says nothing of this one.
    let elsewhere = Cursor { run: SomeId("another".into()), ..moved.cursor };
    assert_eq!(since(Some(&elsewhere)).await.kind, ChangesKind::Full);
    core.stop().await;
}
