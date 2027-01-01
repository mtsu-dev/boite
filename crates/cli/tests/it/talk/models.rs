//! The model that an agent asks for, on what its owner left it.

use super::{decide, row, said, said_in};
use crate::{
    commands::boite,
    core::{Core, Folder, commands, holds, soon, words},
    mochis::born_beside,
    team::spawn,
};
use api::{
    ThreadId,
    messages::Role,
    providers::{SetEnabled, SetEnabledParams},
    questions::{self, Answered, Asked, List, Question},
    talk, team,
    threads::{Archive, Create, Remove},
    turns::{Finished, Started, Turn, TurnStatus},
};
use serde_json::json;

/// A core with an agent that has two models.
async fn with_two_models(folder: &Folder, id: &str) -> Core {
    lists(folder, id, "small large");
    Core::start(folder).await
}

fn lists(folder: &Folder, id: &str, models: &str) {
    let profile = json!({ std::env::consts::OS: {
        "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
        "env": { "BOITE_ECHO_MODELS": models },
    } });
    crate::providers::describe(folder, id, json!([]), json!({ "profiles": profile }));
}

async fn card(core: &mut Core, thread: ThreadId) -> Question {
    core.hear::<Asked>(|asked| asked.0.thread_id == thread && json!(asked.0)["modelSwitch"] == true).await.0
}

/// Whoever says yes hears why it comes to nothing, and the card waits for another answer.
pub async fn refuses(core: &Core, card: &Question, why: &str) {
    let given = json!({ "threadId": card.thread_id, "questionId": card.id, "optionIds": ["once"] });
    let problem = core.refused::<questions::Answer>(given).await;
    assert_eq!(problem.data.unwrap_or_default()["says"], why, "{}", problem.message);
    assert_eq!(core.ask::<List>(json!({ "threadId": card.thread_id })).await.len(), 1);
    decide(core, card, "refuse").await;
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
        // Its parent hears of the stop, in a turn that is not the one of its result.
        core.hear::<Finished>(|event| event.0.thread_id == id).await;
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
async fn a_subagent_told_to_go_on_waits_for_no_end_of_a_turn() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;
    let child = spawn(&core, id, "/pause 60000").await;
    core.hear::<Started>(|event| event.0.thread_id == child).await;
    core.ask::<team::StopTeam>(json!({ "threadId": id, "agentId": child })).await;
    // Its parent hears of it.
    core.hear::<Finished>(|event| event.0.thread_id == id).await;

    let lines = [format!("thread model lister/large --thread {child}"), format!("delegate resume {child}")];
    let turn = core.prompt(id, &commands(lines)).await;
    let card = card(&mut core, id).await;
    holds(&card.text, &[" to lister/large (default effort) now?"]);
    core.finished(turn.id).await;
    holds(&said_in(&core, &turn).await, &[&format!("continued: {child}")]);
    assert_eq!(last(&folder, child).status, TurnStatus::Stopped, "it waits for the answer");
    decide(&core, &card, "once").await;
    // It has its task again, which takes a minute.
    let turn = core.hear::<Started>(|event| event.0.thread_id == child).await.0;
    assert_eq!(turn.execution.model.as_deref(), Some("large"));
    let told = core.messages(child).await.iter().map(|message| words(&message.parts)).collect::<String>();
    holds(&told, &["Continue your task from where your last turn stopped (it ended stopped)"]);
    core.stop().await;
}

/// The command may say no to the card of a change with nobody at a terminal, never yes.
#[tokio::test]
async fn a_script_lets_no_agent_change_its_model() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;
    said(&mut core, id, &commands(["thread model lister/large"])).await;
    let card = card(&mut core, id).await;
    let answer = |word: &str| boite(&folder, &["answer", &id.to_string(), &card.id.to_string(), word]);
    for yes in ["once", "allow"] {
        let refused = answer(yes).unwrap_err();
        assert!(refused.contains("a script does not approve this card"), "{yes}: {refused}");
    }
    assert_eq!(core.ask::<List>(json!({ "threadId": id })).await.len(), 1, "it still waits for the owner");
    answer("refuse").unwrap();
    let given = core.hear::<Answered>(|event| event.question_id == card.id).await.answer.unwrap();
    assert_eq!((given.option_ids, given.by_script), (vec!["refuse".to_string()], Some(true)));
    assert_ne!(row(&core, id).await["model"], "large");
    core.stop().await;
}

/// Its owner said yes to a change that reads little again.
#[tokio::test]
async fn a_subagent_that_got_long_meanwhile_stays_where_it_is() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;
    let child = spawn(&core, id, "/ask how long?\n/context 110000\n/pause 60000").await;
    let question = core.hear::<Asked>(|asked| asked.0.thread_id == child).await.0;
    // Its parent hears of the question first.
    core.hear::<Finished>(|event| event.0.thread_id == id).await;
    let card = at_once(&mut core, id, &format!("thread model lister/large --thread {child} --now")).await;
    assert!(!card.text.contains("without its prompt cache"), "{}", card.text);
    core.reply(&question, "very").await;
    soon("it got long", async || row(&core, child).await["context"]["tokens"] == 110_000).await;
    decide(&core, &card, "once").await;
    core.hear::<Finished>(|event| event.0.thread_id == child && event.0.status == TurnStatus::Done).await;
    let told = "stopped your last turn to switch your model, but the switch did not happen: you still run on lister/";
    holds(&core.last_words(child).await, &[told, "Continue your task from where it stopped"]);
    assert_ne!(row(&core, child).await["model"], "large");
    core.stop().await;
}

/// Its turn failed meanwhile, so nothing goes on that could say why.
#[tokio::test]
async fn a_subagent_at_rest_that_got_long_changes_only_if_it_is_asked_again() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;
    let child = spawn(&core, id, "/ask how long?\n/context 110000\n/fail no").await;
    let question = core.hear::<Asked>(|asked| asked.0.thread_id == child).await.0;
    core.hear::<Finished>(|event| event.0.thread_id == id).await;
    let wanted = format!("thread model lister/large --thread {child} --now");
    let first = at_once(&mut core, id, &wanted).await;
    core.reply(&question, "very").await;
    core.hear::<Finished>(|event| event.0.thread_id == child && event.0.status == TurnStatus::Error).await;
    // Its parent hears of that.
    core.hear::<Finished>(|event| event.0.thread_id == id).await;
    refuses(&core, &first, "model-long").await;
    assert_ne!(row(&core, child).await["model"], "large");

    let again = at_once(&mut core, id, &wanted).await;
    holds(&again.text, &["without its prompt cache"]);
    decide(&core, &again, "once").await;
    assert_eq!(row(&core, child).await["model"], "large");
    core.stop().await;
}

/// The tools of a conversation are known by the names that its own agent gives them.
#[tokio::test]
async fn a_conversation_that_cannot_move_says_so_to_whoever_lets_it() {
    let folder = Folder::new();
    lists(&folder, "lister", "small large");
    let mut core = with_two_models(&folder, "other").await;
    let beside = core.thread_with(&folder, "lister").await;
    let asked = json!({ "projectId": beside.project_id, "providerId": "lister", "accountId": beside.account_id,
        "context": { "tools": ["Read"] }, "subscribe": true });
    let id = core.ask::<Create>(asked).await.read().unwrap().id;
    said(&mut core, id, &commands(["thread model other/large"])).await;
    let card = card(&mut core, id).await;
    let given = json!({ "threadId": id, "questionId": card.id, "optionIds": ["once"] });
    let why = core.refused::<questions::Answer>(given).await;
    assert_eq!(why.data.unwrap_or_default()["says"], "context-tools", "{}", why.message);
    assert_eq!(row(&core, id).await["providerId"], "lister");
    decide(&core, &card, "refuse").await;
    core.stop().await;
}

/// It does not go on behind the back of whoever said yes to something else.
#[tokio::test]
async fn a_subagent_waits_until_its_owner_keeps_what_it_runs_on() {
    let folder = Folder::new();
    lists(&folder, "lister", "small large");
    let mut core = with_two_models(&folder, "other").await;
    let id = core.thread_with(&folder, "lister").await.id;
    let child = spawn(&core, id, "/pause 60000").await;
    core.hear::<Started>(|event| event.0.thread_id == child).await;
    core.ask::<team::StopTeam>(json!({ "threadId": id, "agentId": child })).await;
    // Its parent hears of it.
    core.hear::<Finished>(|event| event.0.thread_id == id).await;
    let lines = [format!("thread model other/large --thread {child}"), format!("delegate resume {child}")];
    let turn = core.prompt(id, &commands(lines)).await;
    let card = card(&mut core, id).await;
    core.finished(turn.id).await;
    core.ask::<SetEnabled>(json!({ "providerId": "other", "enabled": false })).await;
    refuses(&core, &card, "model-account").await;
    let turn = core.hear::<Started>(|event| event.0.thread_id == child).await.0;
    assert_eq!((&*turn.execution.provider_id, last(&folder, child).id), ("lister", turn.id));
    core.stop().await;
}

/// What an agent runs on itself has nothing to do with what it wants for another conversation.
#[tokio::test]
async fn a_yes_to_one_card_leaves_the_other_ones() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let [id, other] = [core.thread_with(&folder, "lister").await.id, core.thread_with(&folder, "lister").await.id];
    let wanted = ["thread model lister/large".to_string(), format!("thread model lister/large --thread {other}")];
    said(&mut core, id, &commands(wanted)).await;
    let cards = [card(&mut core, id).await, card(&mut core, id).await];
    for card in &cards {
        decide(&core, card, "once").await;
    }
    for thread in [id, other] {
        assert_eq!(row(&core, thread).await["model"], "large");
    }
    core.stop().await;
}

/// Nobody is asked any more about what its owner chose meanwhile, nor about what was put away or deleted.
#[tokio::test]
async fn a_card_that_comes_too_late_is_taken_back() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;
    for how in ["chosen", "archived", "deleted"] {
        let other = core.thread_with(&folder, "lister").await.id;
        said(&mut core, id, &commands([&format!("thread model lister/large --thread {other}")])).await;
        let card = card(&mut core, id).await;
        match how {
            "chosen" => drop(core.change(other, json!({ "model": "small" })).await),
            "archived" => drop(core.ask::<Archive>(json!({ "threadId": other, "archived": true })).await),
            _ => drop(core.ask::<Remove>(json!({ "threadId": other })).await),
        }
        let told = core.hear::<Answered>(|told| told.question_id == card.id).await;
        assert!(told.answer.is_none());
        assert!(core.ask::<List>(json!({ "threadId": id })).await.is_empty(), "{how}");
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

/// The card goes with the answer that is taken back, and what it asked with the card.
#[tokio::test]
async fn a_switch_is_asked_for_again_after_a_retry() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let id = core.thread_with(&folder, "lister").await.id;
    let child = spawn(&core, id, "/pause 60000").await;
    core.hear::<Started>(|event| event.0.thread_id == child).await;
    let wanted = format!("thread model lister/large --thread {child} --now");
    let first = at_once(&mut core, id, &wanted).await;
    let asked = *core.said_by(Role::User, id).await.last().unwrap();
    core.rewind(id, asked).await;
    assert!(core.hear::<Answered>(|told| told.question_id == first.id).await.answer.is_none());

    let turn = core.prompt(id, &commands([&wanted])).await;
    core.finished(turn.id).await;
    let told = said_in(&core, &turn).await;
    assert!(!told.contains("another model request is pending"), "{told}");
    let again = core.ask::<List>(json!({ "threadId": id })).await;
    assert_eq!(again.len(), 1, "{told}");
    decide(&core, &again[0], "refuse").await;
    core.stop().await;
}

/// Until the turn that a switch stops is over, somebody may want something else.
#[cfg(unix)]
#[tokio::test]
async fn a_subagent_stopped_for_a_switch_goes_on_whatever_becomes_of_it() {
    use crate::team::spawn_with;
    let folder = Folder::new();
    lists(&folder, "lister", "small large huge");
    let mut core = Core::start(&folder).await;
    let id = core.thread_with(&folder, "lister").await.id;
    let gate = |name: &str| folder.path().join(name);
    // It stands still, so it hears that it is stopped only once it may go. It has some seconds before it is killed.
    let holds_on = format!(
        "/shell kill -STOP $PPID; touch '{}'; while [ ! -e '{}' ]; do sleep 0.05; done; kill -CONT $PPID\n",
        gate("held").display(),
        gate("go").display()
    );
    let child = spawn_with(&core, id, &holds_on, json!({ "requestId": "holds on" })).await;
    let (made, not_made) = ("switched your model to", "but the switch did not happen: you still run on");
    // What its parent wants at once, what it wants next in the same turn and hears of that, and what the child hears.
    let rounds = [
        ("large", None, not_made, "small"),
        ("large", Some(("small", "target: another model request is pending")), made, "large"),
        // It was trusted with these.
        ("small", Some(("huge", "it continues on the new model")), made, "huge"),
        ("small", Some(("huge", "unchanged")), not_made, "huge"),
    ];
    for (wanted, next, told, model) in rounds {
        if next.is_some() {
            core.prompt(child, &holds_on).await;
        }
        soon("the subagent stands still", async || gate("held").exists()).await;
        let at_once = format!("thread model lister/{wanted} --thread {child} --now");
        let next_one = next.map(|(model, _)| format!("thread model lister/{model} --thread {child}"));
        let turn = core.prompt(id, &commands([at_once].into_iter().chain(next_one))).await;
        let asked = if wanted == "large" { Some(card(&mut core, id).await) } else { None };
        core.finished(turn.id).await;
        holds(&said_in(&core, &turn).await, &[next.map_or("", |(_, says)| says)]);
        if let Some(asked) = asked {
            decide(&core, &asked, "allow").await;
        }
        if next.is_none() {
            // Its owner picks another one after saying yes.
            core.change(child, json!({ "model": model })).await;
        }
        std::fs::write(gate("go"), "").unwrap();
        core.hear::<Finished>(|event| event.0.thread_id == child && event.0.status == TurnStatus::Done).await;
        let told = format!("{told} lister/{model} (default effort)");
        holds(&core.last_words(child).await, &[&told, "Continue your task from where it stopped"]);
        assert_eq!(row(&core, child).await["model"], model);
        // Its parent hears its result, and it is put away unless its owner has it stay.
        core.hear::<Finished>(|event| event.0.thread_id == id).await;
        if next.is_none() {
            soon("it is put away", async || row(&core, child).await["archived"] == true).await;
            core.ask::<Archive>(json!({ "threadId": child, "archived": false })).await;
        }
        for name in ["held", "go"] {
            std::fs::remove_file(gate(name)).unwrap();
        }
    }
    core.stop().await;
}

#[tokio::test]
async fn a_provider_that_is_turned_off_is_nobodys_choice() {
    let folder = Folder::new();
    lists(&folder, "lister", "small large");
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
    refuses(&core, &card, "model-account").await;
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
    refuses(&core, &asked, "model-beyond").await;
    assert_eq!(row(&core, other).await["model"], "large");
    let told = said(&mut core, id, &(wanted("small") + &commands([format!("thread model --thread {other}")]))).await;
    assert_eq!(told.matches("target: expected a reachable local thread").count(), 2, "{told}");

    // The level it starts at anyway is now its own.
    said(&mut core, id, &commands(["thread model --effort high"])).await;
    let asked = card(&mut core, id).await;
    let text = "Set effort to high instead of following the model default in this conversation from the next turn?";
    assert_eq!(asked.text, text);
    decide(&core, &asked, "once").await;
    assert_eq!(row(&core, id).await["effort"], "high");
    core.stop().await;
}

/// Neither has a project, so neither finds the other.
#[tokio::test]
async fn a_mochi_does_not_choose_what_another_one_runs_on() {
    let folder = Folder::new();
    let mut core = with_two_models(&folder, "lister").await;
    let near = core.thread_with(&folder, "lister").await;
    let (_, own) = born_beside(&mut core, &near, "Pixel").await;
    let (_, other) = born_beside(&mut core, &near, "Vega").await;
    // Nor what one of its own projects does, which it may lead otherwise.
    let lines = [
        format!("thread model lister/large --thread {other}"),
        format!("thread model lister/large --thread {}", near.id),
        format!("thread model --thread {}", near.id),
    ];
    let told = said(&mut core, own, &commands(lines)).await;
    assert_eq!(told.matches("error: target: expected a reachable local thread\n").count(), 3, "{told}");
    core.stop().await;
}
