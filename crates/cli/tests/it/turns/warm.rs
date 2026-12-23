//! A conversation that waits for its agents is asked for one word before its provider forgets it.

use super::turns;
use crate::{
    core::{Core, Folder, commands, soon, words},
    team::{only_echo, spawn},
};
use api::{
    RequestId, ThreadId, Time,
    messages::Role,
    permissions::Requested,
    questions::{self, Asked},
    threads::{AboutParams, MarkRead, Snooze, ThreadParams, ThreadStatus, Unsubscribe},
    turns::{Finished, Operation, Started, Turn, TurnStatus},
};
use serde_json::{Value, json};
use std::time::Duration;

const PING: &str = "Cache keepalive: reply ok, no tools.";
/// A cache of five minutes, and what each turn finds in it.
const CACHED: &str = "/cached 300 500\nwork";

/// A conversation that waits for an agent, whose turn is just over.
struct Scene {
    folder: Folder,
    core: Core,
    thread: ThreadId,
    /// Another one, for what has the core look at its timers.
    other: ThreadId,
    /// What its agent waits for.
    asked: RequestId,
}

impl Scene {
    async fn new(prompt: &str, more: Value) -> Self {
        let folder = Folder::new();
        // A word takes a moment, so that a ping can be met on its way.
        let mut core = Core::start_with(&folder, [("BOITE_ECHO_PACE", "100".to_string())]).await;
        only_echo(&core).await;
        core.keep_agents().await;
        core.set(json!({ "autoCompact": null, "cacheKeepalive": { "hours": 12 } })).await;
        core.set(more).await;
        let (thread, other) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
        core.turn(thread, prompt).await;
        assert!(!is_planned(&folder), "it waits for nobody");
        spawn(&core, thread, "/allow rest").await;
        let asked = core.hear::<Requested>(|_| true).await.0.id;
        core.turn(thread, prompt).await;
        Self { folder, core, thread, other, asked }
    }

    /// Its provider is about to forget it.
    fn ages(&self) {
        let at = "'$.promptCache.at'";
        let ages = format!("UPDATE threads SET data = json_set(data, {at}, data ->> {at} - 200000) WHERE id = ?1");
        assert_eq!(self.folder.journal().execute(&ages, [self.thread.to_string()]).unwrap(), 1);
    }

    /// The time of its ping comes. A core that is asked for something later looks at all its timers.
    async fn fire(&self) {
        let due = r#"UPDATE timers SET at = 0 WHERE what LIKE '{"Warm"%'"#;
        assert_eq!(self.folder.journal().execute(due, []).unwrap(), 1, "a ping is planned");
        for until in [Some(Time::now() + Duration::from_secs(3600)), None] {
            self.core.ask::<Snooze>(json!({ "threadId": self.other, "until": until })).await;
        }
    }

    async fn pinged(&mut self) -> Turn {
        self.core.hear::<Finished>(|Finished(turn)| turn.execution.operation == Some(Operation::Keepalive)).await.0
    }

    async fn pings(&self) -> usize {
        let is_ping = |turn: &Turn| turn.execution.operation == Some(Operation::Keepalive);
        turns(&self.core, self.thread).await.iter().filter(|turn| is_ping(turn)).count()
    }
}

fn is_planned(folder: &Folder) -> bool {
    let sql = r#"SELECT count(*) FROM timers WHERE what LIKE '{"Warm"%'"#;
    folder.journal().query_row(sql, [], |row| row.get::<_, u32>(0)).unwrap() > 0
}

#[tokio::test]
async fn one_that_waits_for_an_agent_is_kept_warm() {
    let mut scene = Scene::new(CACHED, json!({})).await;
    let thread = scene.thread;
    assert!(is_planned(&scene.folder));
    scene.core.ask::<MarkRead>(json!({ "threadId": thread })).await;
    scene.core.call::<Unsubscribe>(ThreadParams { thread_id: thread }).await;

    scene.ages();
    scene.fire().await;
    let ping = scene.pinged().await;
    assert_eq!((ping.thread_id, ping.status, ping.execution.automatic), (thread, TurnStatus::Done, Some(true)));
    assert_eq!(ping.usage.as_ref().unwrap().cache_read_tokens, 500);
    let messages = scene.core.messages(thread).await;
    let [.., asked, answer] = &messages[..] else { panic!("{messages:?}") };
    assert_eq!((asked.head.role, asked.head.turn_id), (Role::System, ping.id));
    let label = "Prompt cache kept warm";
    assert_eq!(json!(asked.parts[0]), json!({ "type": "text", "text": PING, "displayText": label }));
    assert_eq!(words(&answer.parts), PING, "nothing else was said to its agent");
    let row = scene.core.row(thread).await;
    assert_eq!((row.status, row.unread), (ThreadStatus::Idle, false));

    // It found the cache, so there is a next one, until its agent is done.
    assert!(is_planned(&scene.folder));
    scene.core.allow(scene.asked).await;
    let told = |Finished(turn): &Finished| turn.thread_id == thread;
    let told = scene.core.hear::<Finished>(told).await.0;
    assert_eq!((told.execution.operation, told.status), (Some(Operation::Delegation), TurnStatus::Done));
    soon("nothing is left to wait for", async || !is_planned(&scene.folder)).await;
    assert_eq!(scene.pings().await, 1);
    scene.core.stop().await;
}

#[tokio::test]
async fn a_ping_that_finds_no_cache_is_the_last() {
    let mut scene = Scene::new("/cached 300\nwork", json!({})).await;
    scene.ages();
    scene.fire().await;
    assert_eq!(scene.pinged().await.status, TurnStatus::Done);
    assert!(!is_planned(&scene.folder));

    // Nor is one tried again whose conversation is gone.
    scene.core.set(json!({ "warmProcessMinutes": 0 })).await;
    scene.core.turn(scene.thread, CACHED).await;
    scene.folder.lose("gone");
    scene.ages();
    scene.fire().await;
    assert_eq!(scene.pinged().await.status, TurnStatus::Error);
    assert!(!is_planned(&scene.folder));
    let row = scene.core.row(scene.thread).await;
    assert_eq!((row.status, row.session_id, row.recovery), (ThreadStatus::Idle, None, None));
    assert_eq!(scene.pings().await, 2);
    scene.core.stop().await;
}

#[tokio::test]
async fn a_result_takes_the_place_of_a_ping() {
    let mut scene = Scene::new(CACHED, json!({})).await;
    let thread = scene.thread;
    scene.ages();
    scene.fire().await;
    scene.core.hear::<Started>(|Started(turn)| turn.execution.operation == Some(Operation::Keepalive)).await;
    scene.core.allow(scene.asked).await;
    assert_eq!(scene.pinged().await.status, TurnStatus::Stopped);
    let told = scene.core.next_end(thread).await;
    assert_eq!((told.execution.operation, told.status), (Some(Operation::Delegation), TurnStatus::Done));
    let row = scene.core.row(thread).await;
    assert_eq!(row.status, ThreadStatus::Idle);
    assert!(!is_planned(&scene.folder));
    scene.core.stop().await;
}

/// What an agent asked for waits for a ping, and so does the answer of its owner. One that is cut takes both away.
#[tokio::test]
async fn a_change_of_model_waits_for_a_ping() {
    let asks = format!("{}{CACHED}", commands(["thread model --effort low"]));
    for is_cut in [true, false] {
        let mut scene = Scene::new(CACHED, json!({})).await;
        let thread = scene.thread;
        let before = scene.core.row(thread).await.effort;
        scene.core.prompt(thread, &asks).await;
        let card = scene.core.hear::<Asked>(|_| true).await.0;
        scene.core.rests(thread).await;
        scene.ages();
        scene.fire().await;
        let is_ping = |Started(turn): &Started| turn.execution.operation == Some(Operation::Keepalive);
        let ping = scene.core.hear::<Started>(is_ping).await.0;
        let open = scene.core.call::<questions::List>(AboutParams { thread_id: Some(thread) }).await;
        assert_eq!(open.iter().map(|question| question.id).collect::<Vec<_>>(), [card.id]);
        let given = json!({ "threadId": thread, "questionId": card.id, "optionIds": ["allow"] });
        scene.core.ask::<questions::Answer>(given).await;
        assert_eq!(scene.core.row(thread).await.effort, before);
        if is_cut {
            scene.core.stop_turn(&ping).await;
            assert_eq!(scene.core.row(thread).await.effort, before);
            // Its owner is asked again, though the answer was for good.
            scene.core.prompt(thread, &asks).await;
            scene.core.hear::<Asked>(|_| true).await;
        } else {
            scene.core.finished(ping.id).await;
            assert_eq!(scene.core.row(thread).await.effort.as_deref(), Some("low"));
        }
        scene.core.stop().await;
    }
}

#[tokio::test]
async fn a_planned_compaction_comes_before_a_ping() {
    let compacts = json!({ "tokens": 100_000, "moments": ["cache-expiry"], "cacheExpiryMinTokens": null,
        "cacheExpiryMinCacheSeconds": null });
    let mut scene = Scene::new(CACHED, json!({ "autoCompact": compacts })).await;
    scene.ages();
    scene.fire().await;
    let is_later = || {
        let sql = r#"SELECT at > 0 FROM timers WHERE what LIKE '{"Warm"%'"#;
        scene.folder.journal().query_row(sql, [], |row| row.get(0)).unwrap_or(false)
    };
    soon("the ping waits", async || is_later()).await;
    assert_eq!(scene.pings().await, 0);
    // Without it, the ping is due again.
    scene.core.set(json!({ "autoCompact": null })).await;
    scene.fire().await;
    assert_eq!(scene.pinged().await.status, TurnStatus::Done);

    // And its person can want none.
    scene.core.set(json!({ "cacheKeepalive": null })).await;
    scene.ages();
    scene.fire().await;
    soon("the wait is over", async || !is_planned(&scene.folder)).await;
    assert_eq!(scene.pings().await, 1);
    scene.core.stop().await;
}
