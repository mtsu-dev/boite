//! The model that an agent asks for, on what its owner left it.

use super::{decide, row, said};
use crate::{
    core::{Core, Folder, commands, holds, words},
    team::spawn,
};
use api::{
    ThreadId,
    providers::{SetEnabled, SetEnabledParams},
    questions::{Asked, Question},
    talk, team,
    threads::Archive,
    turns::{Finished, Started, Turn, TurnStatus},
};
use serde_json::json;

/// A core with an agent that has two models.
async fn with_two_models(folder: &Folder, id: &str) -> Core {
    lists_two(folder, id);
    Core::start(folder).await
}

fn lists_two(folder: &Folder, id: &str) {
    let profile = json!({ std::env::consts::OS: {
        "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
        "env": { "BOITE_ECHO_MODELS": "small large" },
    } });
    crate::providers::describe(folder, id, json!([]), json!({ "profiles": profile }));
}

async fn card(core: &mut Core, thread: ThreadId) -> Question {
    core.hear::<Asked>(|asked| asked.0.thread_id == thread && json!(asked.0)["modelSwitch"] == true).await.0
}

/// The last turn of a conversation, over or not.
fn last(folder: &Folder, thread: ThreadId) -> Turn {
    let sql = "SELECT data FROM turns WHERE thread = ?1 ORDER BY queued DESC, rowid DESC LIMIT 1";
    let turn: String = folder.journal().query_row(sql, [thread.to_string()], |row| row.get(0)).unwrap();
    serde_json::from_str(&turn).unwrap()
}

/// Asks for a change that does not wait for the end of the turn, nor does its card.
async fn at_once(core: &mut Core, thread: ThreadId, wanted: &str) -> Question {
    let turn = core.prompt(thread, &commands([wanted])).await.id;
    let asked = card(core, thread).await;
    core.finished(turn).await;
    asked
}

#[tokio::test]
async fn a_subagent_that_was_stopped_goes_on_once_its_owner_says_on_what() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;

    // Two times: it is allowed what its parent wants for it, then stopped again before the owner answers.
    for (model, goes_on) in [("large", true), ("small", false)] {
        // The same task asked twice would be the same subagent.
        let child = spawn(&core, id, &format!("/pause 60000\nthe {model} shed")).await;
        core.hear::<Started>(|event| event.0.thread_id == child).await;
        let member = json!({ "threadId": id, "agentId": child });
        said(&mut core, id, &commands([&format!("thread model lister/{model} --thread {child}")])).await;
        assert!(row(&core, child).await["status"] != "idle", "it works on until it is stopped");
        core.ask::<team::StopTeam>(member.clone()).await;
        let card = card(&mut core, id).await;
        holds(&card.text, &[&format!(" to lister/{model} (default effort) now?")]);
        assert_eq!(core.ask::<team::ResumeTeam>(member.clone()).await.agents, [child]);
        assert_eq!(last(&folder, child).status, TurnStatus::Stopped, "it waits for the answer");
        if !goes_on {
            core.ask::<team::StopTeam>(member.clone()).await;
        }
        decide(&core, &card, "once").await;
        assert_eq!(row(&core, child).await["model"], model);
        if goes_on {
            let turn = core.hear::<Started>(|event| event.0.thread_id == child).await.0;
            assert_eq!(turn.execution.model.as_deref(), Some("large"));
            let told = core.messages(child).await.iter().map(|message| words(&message.parts)).collect::<String>();
            holds(&told, &["Continue your task from where your last turn stopped"]);
            // Its result starts a turn of its parent.
            core.hear::<Finished>(|event| event.0.thread_id == id).await;
        } else {
            assert_eq!(last(&folder, child).status, TurnStatus::Stopped, "stopped for good");
        }
    }
    core.stop().await;
}

#[tokio::test]
async fn a_switch_at_once_leaves_a_subagent_at_rest_where_it_is() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;
    let child = spawn(&core, id, "hello").await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    // It reads the result.
    core.hear::<Finished>(|event| event.0.thread_id == id).await;
    let told = said(&mut core, id, &commands(["thread model lister/large --now"])).await;
    holds(&told, &["now: expected a direct delegate of this thread as the target"]);
    // One that is done is put away. Its owner has it stay.
    let wanted = format!("thread model lister/large --thread {child} --now");
    let told = said(&mut core, id, &commands([&wanted])).await;
    holds(&told, &["threadId: expected an open local conversation or delegate"]);
    core.ask::<Archive>(json!({ "threadId": child, "archived": false })).await;
    let card = at_once(&mut core, id, &wanted).await;
    holds(&card.text, &[" to lister/large (default effort) now?"]);
    let before = last(&folder, child).id;
    decide(&core, &card, "once").await;
    let after = last(&folder, child);
    assert_eq!(
        (&row(&core, child).await["model"], after.id, after.status),
        (&json!("large"), before, TurnStatus::Done)
    );
    core.stop().await;
}

/// Until the turn that a switch stops is over, somebody may want something else.
#[cfg(unix)]
#[tokio::test]
async fn a_subagent_stopped_for_a_switch_goes_on_whatever_becomes_of_it() {
    use crate::{core::soon, team::spawn_with};
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;
    let gate = |name: &str| folder.path().join(name);
    let waits = |name: &str| format!("/shell while [ ! -e '{}' ]; do sleep 0.05; done\n", gate(name).display());
    // It stands still, so it hears that it is stopped only once it may go. It has some seconds before it is killed.
    let holds_on = format!(
        "/shell kill -STOP $PPID; touch '{}'; while [ ! -e '{}' ]; do sleep 0.05; done; kill -CONT $PPID\n",
        gate("held").display(),
        gate("go").display()
    );
    for (number, by_owner) in [(1, true), (2, false)] {
        let named = json!({ "requestId": format!("round {number}") });
        let child = spawn_with(&core, id, &holds_on, named).await;
        soon("the subagent stands still", async || gate("held").exists()).await;
        let wish = |model: &str| commands([&format!("thread model lister/{model} --thread {child}")]);
        let more = if by_owner { String::new() } else { waits("decided") + &wish("small") };
        let turn = core.prompt(id, &(wish("large --now") + &more)).await.id;
        let asked = card(&mut core, id).await;
        decide(&core, &asked, "allow").await;
        std::fs::write(gate("decided"), "").unwrap();
        let told = if by_owner {
            core.change(child, json!({ "model": "small" })).await;
            "stopped your last turn to switch your model, but the switch did not happen: you still run on lister/small"
        } else {
            "switched your model to lister/small (default effort) and stopped your last turn for it"
        };
        core.finished(turn).await;
        std::fs::write(gate("go"), "").unwrap();
        core.hear::<Finished>(|event| event.0.thread_id == child && event.0.status == TurnStatus::Done).await;
        holds(&core.last_words(child).await, &[told, "Continue your task from where it stopped"]);
        assert_eq!(row(&core, child).await["model"], "small");
        for name in ["held", "go", "decided"] {
            std::fs::remove_file(gate(name)).unwrap();
        }
        core.hear::<Finished>(|event| event.0.thread_id == id).await;
    }
    core.stop().await;
}

#[tokio::test]
async fn a_provider_that_is_turned_off_is_nobodys_choice() {
    let folder = Folder::new();
    lists_two(&folder, "lister");
    let mut core = with_two_models(&folder, "other").await;
    let id = core.thread_with(&folder, "lister").await.id;
    let switch = |on| SetEnabledParams { provider_id: "other".into(), enabled: on };
    let wanted = commands(["thread model other/large"]);
    core.call::<SetEnabled>(switch(false)).await;
    let told = said(&mut core, id, &wanted).await;
    assert!(told.contains("error: ") && !told.contains("Applies from"), "{told}");

    core.call::<SetEnabled>(switch(true)).await;
    said(&mut core, id, &wanted).await;
    let card = card(&mut core, id).await;
    core.call::<SetEnabled>(switch(false)).await;
    decide(&core, &card, "once").await;
    assert_eq!(row(&core, id).await["providerId"], "lister", "it stays where it is");
    core.stop().await;
}

#[tokio::test]
async fn another_conversation_changes_only_while_it_may_be_spoken_to() {
    let folder = Folder::new();
    let levels = json!([{ "id": "low", "label": "Low" }, { "id": "high", "label": "High" }]);
    let models = json!([
        { "id": "small", "name": "Small", "effort": { "default": "high", "levels": levels } },
        { "id": "large", "name": "Large" },
    ]);
    let profile = json!({ std::env::consts::OS: {
        "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
    } });
    crate::providers::describe(&folder, "lister", json!([]), json!({ "profiles": profile, "models": models }));
    let mut core = Core::start(&folder).await;
    let [id, other] = [core.thread_with(&folder, "lister").await.id, core.thread_with(&folder, "lister").await.id];
    for thread in [id, other] {
        core.change(thread, json!({ "model": "small" })).await;
    }

    // What a turn became does not matter once it is over, and nothing starts again.
    let failed = core.prompt(other, "/fail no").await.id;
    assert_eq!(core.finished(failed).await.status, TurnStatus::Error);
    let wanted = |model: &str| commands([&format!("thread model lister/{model} --thread {other}")]);
    said(&mut core, id, &wanted("large")).await;
    let asked = card(&mut core, id).await;
    let options: Vec<_> = asked.options.iter().map(|option| &*option.id).collect();
    assert_eq!(options, ["refuse", "once"], "each change of another conversation is asked for");
    decide(&core, &asked, "once").await;
    assert_eq!((&row(&core, other).await["model"], last(&folder, other).id), (&json!("large"), failed));

    // Its owner closes it to the others before saying yes.
    said(&mut core, id, &wanted("small")).await;
    let asked = card(&mut core, id).await;
    let off = json!({ "mode": "off", "resources": "", "remote": false, "paused": false });
    core.ask::<talk::Configure>(json!({ "threadId": other, "config": off })).await;
    decide(&core, &asked, "once").await;
    assert_eq!(row(&core, other).await["model"], "large");
    holds(&said(&mut core, id, &wanted("small")).await, &["target: expected a reachable local thread"]);

    // The level it starts at anyway is now its own.
    said(&mut core, id, &commands(["thread model --effort high"])).await;
    let asked = card(&mut core, id).await;
    let text = "Set effort to high instead of following the model default in this conversation from the next turn?";
    assert_eq!(asked.text, text);
    decide(&core, &asked, "once").await;
    assert_eq!(row(&core, id).await["effort"], "high");
    core.stop().await;
}
