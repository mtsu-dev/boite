//! What does not come in, and what the log says of it.

use super::{
    Before,
    kept::a_mochi,
    logged,
    next::{all_here, to_come},
};
use crate::core::{Core, Folder, soon};
use api::{
    Empty,
    logs::{Summarize, SummaryParams},
    messages::Prompts,
    mochis,
    threads::{AboutParams, Stats, ThreadParams},
    trash, usage,
};
use serde_json::json;

/// Each stays for a reason of its own, and all that a person could see there is here.
#[tokio::test]
async fn no_conversation_stays_there_without_a_word() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let threads = [1, 2, 3, 4, 5, 6, 7, 8, 9].map(|number| before.thread(number, 900 - number));
    let [lives, private, helper, team, lost, former, operator, old, odd] = threads;
    for (number, thread) in (1..).zip(threads) {
        before.turn(thread, number, "done", &format!("words of {number}"));
    }
    let used = json!({ "inputTokens": 100, "outputTokens": 0, "cacheReadTokens": 0, "cacheWriteTokens": 0 });
    before.db.execute("UPDATE turns SET usage = ?1", [used.to_string()]).unwrap();
    before.set(private, "incognito = 1");
    before.set(helper, &format!("parent_thread_id = '{private}'"));
    before.set(team, "team_id = 'team', project_id = NULL");
    before.set(lost, "project_id = 'prj_00000000000000000077'");
    // Of the days when a mochi had a conversation for each thing it did.
    before.set(former, "agent_session_id = 'agt_session_00000000000000000077', project_id = NULL, archived = 1");
    let id = a_mochi(&before, operator);
    // Or it begins a turn at once, which counts as well, and then a conversation of its own.
    before.db.execute("DELETE FROM settings WHERE key LIKE 'agents:pending:%'", []).unwrap();
    let sql = "UPDATE agent_entities SET data = json_set(data, '$.builtin', 'contacts') WHERE kind = 'profile'";
    before.db.execute(sql, []).unwrap();
    before.deleted(old, old, 31);
    before.set(odd, "status = 'idle', permission_mode = 'of another time'");
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(to_come(&folder), 0);
    let mut here = core.threads().await.into_iter().map(|thread| thread.id).collect::<Vec<_>>();
    here.sort_by_key(ToString::to_string);
    assert_eq!(here, [lives, former, operator]);
    assert_eq!(core.last_words(former).await, "words of 6");
    let mochis = core.call::<mochis::Get>(mochis::GetParams::default()).await.profiles;
    let [mochi] = &mochis[..] else { panic!("one of its kind: {mochis:?}") };
    assert_eq!((mochi.id.to_string(), mochi.builtin), (id, Some(mochis::Builtin::Contacts)));
    assert!(mochi.own.domain.contains("switchboard"), "it says what this version has it say: {}", mochi.own.domain);
    // The import empties it at its end, or a change of the settings did just before, and then the log has no word of it.
    assert!(core.call::<trash::Deleted>(Empty {}).await.read().unwrap().is_empty());
    let words = "SELECT count(*) FROM messages WHERE thread = ?1";
    let words = folder.journal().query_row(words, [old.to_string()], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(words, 0, "nobody could find them");
    let used = core.call::<usage::Get>(AboutParams::default()).await.total.input_tokens;
    soon("the import is over", async || logged(&folder).contains("1 things could not be read")).await;
    core.stop().await;
    let log = logged(&folder);
    for why in [
        "2 conversations stay there: what is incognito",
        "1 conversations stay there: the teams of mochis ended long ago",
        "1 conversations stay there: that journal does not say what their project was",
        &format!("{odd} stays there: "),
    ] {
        assert!(log.contains(why), "{why}: {log}");
    }
    assert!((600..700).contains(&used), "what was private is not told, nor what cannot be read: {used}");
}

/// Settings shows what is a warning under what went wrong on this machine.
#[tokio::test]
async fn a_takeover_that_lost_nothing_is_no_problem() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.turn(thread, 1, "done", "hello");
    before.left();
    let core = Core::start(&folder).await;
    soon("the import is over", async || logged(&folder).contains(" 0 things could not be read")).await;
    let problems = core.call::<Summarize>(SummaryParams::default()).await.problems;
    assert!(problems.iter().all(|problem| problem.source != "import"), "{problems:?}");
    core.stop().await;
}

/// Before it became a message of the system, a compaction that a person asked for was one of theirs.
#[tokio::test]
async fn a_compaction_of_long_ago_is_no_prompt() {
    let folder = Folder::new();
    let before = Before::in_place(&folder);
    let thread = before.thread(1, 900);
    before.turn(thread, 1, "done", "hello");
    let compaction = before.turn(thread, 2, "done", "/compact");
    let ran = json!({ "providerId": "echo", "accountId": "acc_00000000000000000001", "model": null, "effort": null,
        "permissionMode": "default", "sessionId": null, "sessionGeneration": 0, "selectionVersion": 0,
        "operation": "compact" });
    let sql = "UPDATE turns SET execution = ?1 WHERE id = ?2";
    before.db.execute(sql, [ran.to_string(), compaction.to_string()]).unwrap();
    before.left();

    let core = Core::start(&folder).await;
    all_here(&folder).await;
    assert_eq!(core.messages(thread).await.len(), 2);
    assert_eq!(core.call::<Stats>(ThreadParams { thread_id: thread }).await.prompts, 1);
    let written = core.call::<Prompts>(ThreadParams { thread_id: thread }).await.prompts;
    assert_eq!(written.iter().map(|prompt| prompt.text.as_str()).collect::<Vec<_>>(), ["hello"]);
    core.stop().await;
}
