//! Making room in the window of an agent, when a person or the settings want it.

use super::turns;
use crate::{
    core::{Core, Folder, script, soon},
    providers::describe,
};
use api::{
    ThreadId,
    devices::{Focus, FocusParams},
    messages::{Part, Trigger},
    questions,
    threads::{CacheSource, Compact, CompactParams, List, MarkRead, ThreadParams, Unsubscribe},
    turns::{Operation, Started, Turn, TurnStatus},
};
use serde_json::{Value, json};

/// A Codex. Its conversation holds as many tokens as the prompt says.
const CODEX: &str = r#"
answer() { printf '{"id":%s,"result":%s}\n' "$id" "$1"; }
tell() { printf '{"method":"%s","params":{"threadId":"%s",%s}}\n' "$1" "$thread" "$2"; }
holds() {
    counts="{\"inputTokens\":$1,\"cachedInputTokens\":0,\"outputTokens\":0,\"totalTokens\":$1}"
    tell thread/tokenUsage/updated "\"tokenUsage\":{\"total\":$counts,\"last\":$counts,\"modelContextWindow\":200000}"
}
while read -r line; do
    id=${line#*'"id":'}
    id=${id%%[,\}]*}
    case "$line" in
        *'"thread/start"'*|*'"thread/resume"'*|*'"thread/fork"'*)
            thread=t$$
            case "$line" in *'"thread/resume"'*) thread=${line#*'"threadId":"'}; thread=${thread%%\"*} ;; esac
            answer "{\"thread\":{\"id\":\"$thread\"},\"model\":\"m\",\"modelProvider\":\"openai\"}" ;;
        *'"turn/start"'*)
            answer '{"turn":{"id":"u"}}'
            case "$line" in *'"85000"'*) holds 85000 ;; *) holds 100000 ;; esac
            tell turn/completed '"turn":{"id":"u","status":"completed"}' ;;
        *'"thread/compact/start"'*)
            answer '{}'
            tell turn/started '"turn":{"id":"v"}'
            tell item/completed '"turnId":"v","item":{"type":"contextCompaction","id":"c"}'
            tell turn/completed '"turn":{"id":"v","status":"completed"}' ;;
        *'"thread/turns/list"'*) answer '{"data":[{"id":"u"}]}' ;;
        *'"id":'*) answer '{}' ;;
    esac
done"#;

/// With a limit of 100 000 tokens, and background compaction.
async fn with_codex(folder: &Folder, args: &[&str]) -> Core {
    let program = json!([{ "kind": "file", "value": script(&folder.path().join("sums-up"), CODEX) }]);
    let profile = json!({ "executable": program, "launch": { "args": args } });
    let more = json!({ "protocol": "codex-appserver", "profiles": { std::env::consts::OS: profile } });
    describe(folder, "sums-up", program, more);
    let core = Core::start(folder).await;
    let rule = json!({ "tokens": 100_000, "moments": ["turn-end"] });
    core.set(json!({ "autoCompact": rule, "backgroundCompaction": true })).await;
    core
}

async fn with_rule(core: &Core, rule: Value) {
    core.set(json!({ "autoCompact": rule })).await;
}

/// The next turn, which nobody asked for.
async fn alone(core: &mut Core, last: &Turn) -> Turn {
    let next = core.hear::<Started>(|Started(next)| next.id != last.id).await.0;
    let done = core.finished(next.id).await;
    let how = &done.execution;
    assert_eq!((how.operation, how.automatic, done.status), (Some(Operation::Compact), Some(true), TurnStatus::Done));
    done
}

async fn look(core: &Core, thread_id: Option<ThreadId>) {
    let shown = FocusParams { thread_id, attentive: true, ..FocusParams::default() };
    core.call::<Focus>(shown).await;
}

/// Whether the sidebar shows something to read there, for a client that does not have it open.
async fn is_unread(core: &Core, thread: ThreadId) -> bool {
    let rows = core.ask::<List>(json!({})).await.read().unwrap();
    rows.iter().find(|row| row.id == thread).unwrap().unread
}

#[tokio::test]
async fn a_full_window_is_compacted() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let asked = CompactParams { thread_id: thread.id, expected_selection_version: None };
    let refused = core.refused::<Compact>(json!(asked)).await;
    assert!(refused.message.contains("no native session"), "{}", refused.message);

    with_rule(&core, json!({ "tokens": 1000, "moments": [] })).await;
    let turn = core.turn(thread.id, "/context 1000\nlong").await;
    alone(&mut core, &turn).await;
    assert_eq!(core.row(thread.id).await.context.unwrap().tokens, 300);
    let last = |parts: Vec<Part>| match parts.last() {
        Some(Part::Compaction { trigger, .. }) => *trigger,
        other => panic!("{other:?}"),
    };
    assert_eq!(last(core.parts(thread.id).await), Trigger::Auto, "nobody asked for it");

    let turn = core.call::<Compact>(asked).await;
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done);
    let messages = core.messages(thread.id).await;
    assert_eq!(json!(messages[messages.len() - 2].parts[0])["displayText"], "Compact context");
    assert_eq!(last(core.parts(thread.id).await), Trigger::Manual);
    core.stop().await;
}

/// A person asks twice before the first one shows, or from two devices.
#[tokio::test]
async fn a_conversation_is_compacted_once_at_a_time() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "one").await;
    let turn = core.prompt(thread, "/ask Which one?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    let refused = core.refused::<Compact>(json!({ "threadId": thread })).await;
    assert_eq!(refused.message, "this thread already has an in-flight turn");
    assert_eq!(refused.data.unwrap()["reason"], "turn-in-flight");
    core.reply(&asked, "this one").await;
    core.finished(turn.id).await;

    let ask = || core.attempt::<Compact>(json!({ "threadId": thread }));
    let (one, other) = tokio::join!(ask(), ask());
    assert!(one.is_ok() != other.is_ok(), "one of them runs");
    core.finished(one.or(other).unwrap().id).await;
    assert_eq!(turns(&core, thread).await.len(), 3);
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_is_compacted_before_its_cache_lapses() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let any = json!({ "tokens": null, "moments": ["cache-expiry"], "cacheExpiryMinTokens": null, "cacheExpiryMinCacheSeconds": null });
    with_rule(&core, any).await;
    let turn = core.turn(thread.id, "/cached 61\nhello").await;
    let cache = core.row(thread.id).await.prompt_cache.unwrap();
    assert_eq!((cache.ttl_seconds, cache.source, cache.account_id), (61, CacheSource::Documented, thread.account_id));

    let done = alone(&mut core, &turn).await;
    assert!(done.queued_at.0 - cache.at.0 >= 1000, "a minute before the end, and not sooner");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_left_full_is_compacted_as_it_is_shown() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let (full, stopped) = (core.thread(&folder).await.id, core.thread(&folder).await.id);
    let turn = core.turn(full, "/context 5000\nlong").await;
    let failed = core.turn(stopped, "/context 5000\n/fail no").await;
    // The limit comes after them, so nothing was planned.
    with_rule(&core, json!({ "tokens": 4000, "moments": [] })).await;
    look(&core, Some(stopped)).await;
    look(&core, Some(full)).await;
    alone(&mut core, &turn).await;
    look(&core, None).await;
    look(&core, Some(full)).await;
    soon("the agent is ready again", async || core.row(full).await.context.unwrap().tokens == 300).await;
    assert_eq!((turns(&core, full).await.len(), turns(&core, stopped).await.len()), (2, 1));
    assert_eq!(turns(&core, stopped).await[0].id, failed.id, "a failure is for its person to look at");
    core.stop().await;
}

#[tokio::test]
async fn each_kind_of_conversation_can_have_its_own_rule() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let own = json!({ "autoCompact": null, "backgroundCompaction": false });
    core.set(json!({ "autoCompact": { "tokens": 1000, "moments": [] }, "compactionByType": { "agent": own } })).await;
    let turn = core.turn(thread, "/context 1000\nlong").await;
    // With the rule of everybody again, the next turn is followed by a compaction. The one before was not.
    core.set(json!({ "compactionByType": {} })).await;
    let next = core.turn(thread, "/context 1000\nagain").await;
    alone(&mut core, &next).await;
    let ids = turns(&core, thread).await.into_iter().map(|turn| turn.id).collect::<Vec<_>>();
    assert_eq!((ids[0], ids[1], ids.len()), (turn.id, next.id, 3));
    core.stop().await;
}

/// Nobody can write in a turn that does the same again.
#[tokio::test]
async fn a_codex_that_sums_up_beside_its_work_has_until_the_limit() {
    let folder = Folder::new();
    let mut core = with_codex(&folder, &[]).await;
    let near = core.thread_with(&folder, "sums-up").await.id;
    let full = core.thread_with(&folder, "sums-up").await.id;
    core.turn(near, "85000").await;
    let turn = core.turn(full, "100000").await;
    // The one that is near its limit has rested for longer by then.
    assert_eq!(alone(&mut core, &turn).await.thread_id, full);
    assert_eq!((turns(&core, near).await.len(), turns(&core, full).await.len()), (1, 2));
    assert_eq!(core.row(near).await.context.unwrap().tokens, 85_000);
    core.stop().await;
}

/// It cannot go on in its copy in the middle of a turn, and the next one could fill what is left.
#[tokio::test]
async fn a_codex_takes_a_copy_before_it_is_full() {
    let folder = Folder::new();
    let mut core = with_codex(&folder, &["-c", "model_provider=own"]).await;
    core.set(json!({ "autoCompact": { "tokens": 100_000, "moments": [] } })).await;
    let thread = core.thread_with(&folder, "sums-up").await.id;
    core.turn(thread, "85000").await;
    let before = core.row(thread).await.session_id;
    soon("it goes on in the copy", async || core.row(thread).await.session_id != before).await;
    assert_eq!(turns(&core, thread).await.len(), 1, "nothing waited for it");
    core.stop().await;
}

#[tokio::test]
async fn neither_a_stop_nor_a_compaction_is_something_to_read() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.call::<Unsubscribe>(ThreadParams { thread_id: thread }).await;
    let turn = core.prompt(thread, "/slow 300\none two three four").await;
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    assert!(!is_unread(&core, thread).await);

    core.turn(thread, "hello").await;
    assert!(is_unread(&core, thread).await);
    core.ask::<MarkRead>(json!({ "threadId": thread })).await;
    let turn = core.call::<Compact>(CompactParams { thread_id: thread, expected_selection_version: None }).await;
    core.finished(turn.id).await;
    assert!(!is_unread(&core, thread).await);
    core.stop().await;
}

#[tokio::test]
async fn a_compaction_that_names_no_size_leaves_it_unknown_until_the_next_answer() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "/compact without a size").await;
    let context = core.row(thread).await.context.unwrap();
    assert_eq!((context.tokens, context.pending, context.before), (0, Some(true), Some(1800)));
    core.turn(thread, "hello").await;
    let context = core.row(thread).await.context.unwrap();
    assert!(context.tokens > 100 && context.pending.is_none() && context.before.is_none(), "{context:?}");
    core.stop().await;
}
