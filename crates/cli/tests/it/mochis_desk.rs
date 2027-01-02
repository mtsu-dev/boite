//! What a mochi hears of the conversations on its desk, and what it and its routines run on.

use crate::{
    core::{Core, Folder, script as script_at},
    mochis::{born, born_beside, count, missed, snapshot, until, woken},
    mochis_cards::raised,
    mochis_passes::{apart, go, run, script},
    providers::{self, describe},
    pulls::{GitHub, failed, link, pull, url},
    team::alone,
};
use api::{
    Empty, Time, incidents,
    mochi_settings::{Apply, Key, Read},
    mochis::{Configure, Ensure, PutOnDesk, Save, SetLimits},
    notebooks::Tidy,
    permissions::{Answer, Requested},
    projects,
    providers::{List, SetEnabled},
    pulls::{Linked, Watch},
    routines::{Checkpoints, Outcome, Run, Save as SaveRoutine},
    threads::{Archive, Snooze, Thread},
    turns::Operation,
};
use serde_json::json;

#[tokio::test]
async fn it_hears_all_that_is_known_of_what_happens_there() {
    let folder = Folder::new();
    let github = GitHub::new(&folder);
    let mut core = github.core(&folder).await;
    let (id, _) = born(&mut core, &folder, "Pixel").await;
    core.ask::<SetLimits>(json!({ "paused": true })).await;
    let other = core.thread(&folder).await.id;
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": other, "watched": true })).await;
    let told = |like: &str| count(&folder, &format!("SELECT count(*) FROM facts WHERE text LIKE '{like}'"));

    let turn = core.prompt(other, "/permit").await;
    let wants = core.hear::<Requested>(|_| true).await.0;
    assert_eq!(told("%the tool \"fake_tool\", described as \"the echo driver asks for a fake tool\". Only%"), 1);
    core.ask::<Answer>(json!({ "threadId": other, "requestId": wants.id, "decision": "allow" })).await;
    core.finished(turn.id).await;

    // One that it only wrote to waits for its next turn.
    folder.journal().execute_batch("UPDATE desk SET origin = 'touched', lasting = 0").unwrap();
    for number in [1, 2, 3] {
        github.show(&pull(number, json!({})));
        link(&core, other, number).await;
    }
    github.show(&pull(1, json!({ "commits": failed("test") })));
    core.ask::<Watch>(json!({ "threadId": other, "url": url(1) })).await;
    let fails = format!(" (1 of 1 failed on aaaaaaa): \"{}\". Its thread is idle; steer it with boite send", url(1));
    assert_eq!(told(&format!("Checks fail on pull request #1 of %{fails}%")), 1);
    assert_eq!(count(&folder, "SELECT count(*) FROM facts WHERE key LIKE 'pull:%' AND wakes"), 0);

    // It hears no more of one that was put away more than a day ago, nor of any while it is paused.
    let refresh = json!({ "threadId": other, "refresh": true });
    let put_away = |archived: bool| json!({ "threadId": other, "archived": archived });
    core.ask::<Archive>(put_away(true)).await;
    let long_ago = Time::now().0 - 25 * 60 * 60_000;
    let old = format!("UPDATE threads SET data = json_set(data, '$.archivedAt', {long_ago}) WHERE id = '{other}'");
    folder.journal().execute_batch(&old).unwrap();
    github.show(&pull(2, json!({ "state": "MERGED" })));
    core.ask::<Linked>(refresh.clone()).await;
    core.ask::<Archive>(put_away(false)).await;
    let own = snapshot(&core).await.profiles.remove(0);
    let paused = json!({ "id": id, "expectedRevision": own.revision, "value": { "status": "paused" } });
    core.ask::<Save>(paused).await;
    github.show(&pull(3, json!({ "state": "MERGED" })));
    core.ask::<Linked>(refresh).await;
    assert_eq!(told("%was merged%"), 0);
    core.stop().await;
}

#[tokio::test]
async fn it_goes_to_a_model_that_has_no_level() {
    let folder = Folder::new();
    let boite = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    let effort =
        json!({ "default": "low", "levels": [{ "id": "low", "label": "Low" }, { "id": "high", "label": "High" }] });
    let models = json!([
        { "id": "big", "name": "Big", "effort": effort, "default": true },
        { "id": "plain", "name": "Plain" },
        { "id": "old", "name": "Old", "effort": effort, "legacy": true },
    ]);
    describe(&folder, "lister", boite, json!({ "models": models }));
    let mut core = alone(&folder).await;
    core.ask::<SetEnabled>(json!({ "providerId": "lister", "enabled": true })).await;
    let other = core.thread_with(&folder, "lister").await;
    let (id, thread) = born_beside(&mut core, &other, "Pixel").await;
    let own = snapshot(&core).await.profiles.remove(0);
    let mut selection = json!(own.own.selection);
    selection["effort"] = json!("high");
    core.ask::<Save>(json!({ "id": id, "expectedRevision": own.revision, "value": { "selection": selection } })).await;

    // An older model of its own agent is offered too, before those of others.
    let read = core.ask::<Read>(json!({ "threadId": thread })).await;
    let choices = read.settings.into_iter().find(|one| one.key == Key::Model).unwrap().choices.unwrap();
    let ids: Vec<_> = choices.iter().map(|choice| &*choice.id).collect();
    assert_eq!(ids, ["lister/big", "lister/plain", "lister/old", "echo/echo"]);

    let mut goes = async |model: &str| {
        let card = raised(&mut core, thread, &format!("settings mochi request model {model} --why Better")).await;
        let own = core.ask::<Apply>(json!({ "threadId": thread, "questionId": card.id })).await.own;
        (own.selection.model.unwrap(), own.selection.effort)
    };
    assert_eq!(goes("lister/old").await, ("old".into(), Some("high".into())), "both have it");
    assert_eq!(goes("lister/plain").await, ("plain".into(), None));
    core.stop().await;
}

/// Its person may let its conversation do more, or less, than it was made with.
#[tokio::test]
async fn a_routine_apart_runs_on_what_its_conversation_does() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    core.change(thread, json!({ "permissionMode": "plan" })).await;
    let look = apart(&core, id, &script(&folder, "")).await;
    core.ask::<Run>(run(&look, "one")).await;
    let pass = snapshot(&core).await.status.remove(0).passes.remove(0).thread_id;
    assert_eq!(json!(core.row(pass).await.permission_mode), "plan");
    go(&folder);
    core.stop().await;
}

/// Its memory is work for a small model: its person lists what it runs on itself, and that says nothing of its passes.
#[tokio::test]
async fn its_memory_is_put_in_order_by_a_small_model() {
    let folder = Folder::new();
    let boite = json!([{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }]);
    let models =
        json!([{ "id": "big", "name": "Big", "default": true }, { "id": "claude-haiku-5-5", "name": "Haiku" }]);
    describe(&folder, "reader", boite, json!({ "protocol": "claude-sdk", "models": models }));
    let core = alone(&folder).await;
    core.ask::<SetEnabled>(json!({ "providerId": "reader", "enabled": true })).await;
    let other = core.thread_with(&folder, "reader").await;
    for (any, model) in [(true, "claude-haiku-5-5"), (false, "big")] {
        assert_eq!(tidied_on(&core, &other, "big", any, model).await.as_deref(), Some(model), "any model: {any}");
    }
    core.stop().await;
}

/// OpenCode has the models of whatever its person signed in to: the small one is not always there.
#[tokio::test]
async fn opencode_puts_its_memory_in_order_on_a_small_model_it_has() {
    let folder = Folder::new();
    script_at(&folder.path().join("bin/opencode"), "echo 1.2.3");
    let core = providers::alone(&folder).await;
    // Its version says that it is this agent, and the list waits for it.
    core.call::<List>(Empty {}).await;
    let other = core.thread_with(&folder, "opencode").await;
    for (small, model) in [("openai/gpt-6-luna", "openai/gpt-6-luna"), ("opencode/kimi-k3", "opencode/big")] {
        let models = ["opencode/big", small].map(|id| json!({ "id": id, "name": id }));
        let kept = json!({ "catalog": { "models": models, "probedAt": Time::now() } });
        let list = "INSERT OR REPLACE INTO documents (id, data) VALUES ('models/' || ?1, ?2)";
        folder.journal().execute(list, [other.account_id.to_string(), kept.to_string()]).unwrap();
        assert_eq!(tidied_on(&core, &other, "opencode/big", true, model).await.as_deref(), Some(model));
    }
    core.stop().await;
}

/// The model on which the memory of a new mochi is put in order. It is paused, and says nothing before.
async fn tidied_on(core: &Core, other: &Thread, model: &str, any: bool, name: &str) -> Option<String> {
    let selection = json!({ "providerId": other.provider_id, "accountId": other.account_id, "model": model,
        "permissionMode": "default" });
    let value = json!({ "name": name, "status": "paused", "selection": selection });
    let id = core.ask::<Save>(json!({ "value": value })).await.id;
    let asked = core.settings(id, |config| config["subagents"]["anyModel"] = json!(any)).await;
    core.ask::<Configure>(asked).await;
    let pass = core.ask::<Tidy>(json!({ "agentId": id })).await.thread_id;
    core.row(pass).await.model
}

/// The hour of a mochi is full: what only it can act on is not lost with the report that it does not hear.
#[tokio::test]
async fn what_needs_a_mochi_outlives_a_full_hour() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, thread) = born(&mut core, &folder, "Pixel").await;
    let look = apart(&core, id, "/say There is ink.").await;
    let check = json!({ "id": look.id, "expectedRevision": look.revision, "value": { "check": "echo ink" } });
    core.ask::<SaveRoutine>(check).await;
    let other = core.thread(&folder).await.id;
    let is_due = async |core: &Core| {
        folder.journal().execute_batch(&missed(&look)).unwrap();
        // The core looks at its timers when one is set.
        core.ask::<Snooze>(json!({ "threadId": other, "until": Time::now().0 + 60_000 })).await;
    };
    let hour = || Time::now().0 / 3_600_000;
    let full = hour();
    let change = format!(
        "INSERT INTO facts (mochi, key, text, wakes, needs, at) VALUES ('{id}', 'bell', 'Who rings?', 0, 1, 2);
         INSERT OR REPLACE INTO documents VALUES ('heard/{thread}', '{{\"hour\":{full},\"told\":60,\"dropped\":0}}')"
    );
    folder.journal().execute_batch(&change).unwrap();
    is_due(&core).await;
    until(&mut core, |shown| shown.routines.iter().any(|one| one.last_outcome == Some(Outcome::Done))).await;
    let waits = count(&folder, "SELECT count(*) FROM facts WHERE key = 'bell' AND turn IS NULL");
    assert!(waits == 1 || hour() != full);
    let said = async |core: &Core| {
        let kept = core.ask::<Checkpoints>(json!({ "agentId": id, "routineId": look.id })).await;
        kept.into_iter().next().unwrap().text.unwrap()
    };
    let first = said(&core).await;
    assert!(first.contains("Not sent") && !first.contains("Passed on") || hour() != full, "{first}");

    // What it found is still news to its mochi, though its check prints the same.
    folder
        .journal()
        .execute_batch("UPDATE documents SET data = json_set(data, '$.told', 0) WHERE id LIKE 'heard/%'")
        .unwrap();
    is_due(&core).await;
    if hour() == full {
        let (_, told) = woken(&mut core, thread, Operation::Event).await;
        assert!(told.contains("There is ink.") && told.contains("Who rings?"), "{told}");
        let second = said(&core).await;
        assert!(second.contains("Sent to the mochi.") && second.contains("Passed on"), "{second}");
    }
    core.stop().await;
}

/// The one that Boite came with works in no project, so it reads and reports nothing there.
#[tokio::test]
async fn the_mochi_that_comes_with_boite_reaches_no_incident() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let other = core.thread(&folder).await;
    let (_, thread) = born_beside(&mut core, &other, "Pixel").await;
    core.set(json!({ "contacts": true, "incidents": true })).await;
    let own = core.ask::<Ensure>(json!({ "kind": "contacts" })).await;
    let own = snapshot(&core).await.sessions.into_iter().find(|session| session.agent_id == own.id).unwrap();
    let project = core.ask::<projects::Add>(json!({ "path": folder.path().join("project") })).await.id;
    let list = |thread: api::ThreadId| json!({ "threadId": thread, "projectId": project });
    core.ask::<incidents::List>(list(thread)).await;
    let why = core.refused::<incidents::List>(list(own.thread_id)).await.message;
    assert!(why.contains("incidents belong to a project"), "{why}");
    core.stop().await;
}
