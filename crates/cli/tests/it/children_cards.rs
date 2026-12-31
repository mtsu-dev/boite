//! The settings cards of a subagent, which are for a person: they outlive its work, and what a person makes of them then
//! is no more work for it.

use crate::{
    core::{Core, Folder, soon},
    team::{alone, spawn},
    turns::turns,
    workflows,
};
use api::{
    ThreadId,
    letters::{Letter, LetterStatus, Origin},
    questions::{self, Asked, Question},
    settings::SettingAsk,
    team::{self, Settlement},
    threads::{self, BackgroundWait},
    turns::{Finished, Started},
    workflows::{Run, RunStatus, Start},
};
use serde_json::json;

const CARD: &str = "/run boite settings request toolSummaries true --why brief";

/// The settings card of a child that also left a question, both asked in the turn that `more` ends.
async fn card(core: &mut Core, child: ThreadId) -> Question {
    let card = core.hear::<Asked>(|event| event.0.thread_id == child && event.0.setting.is_some()).await.0;
    assert!(matches!(&card.setting, Some(SettingAsk::Change { key, .. }) if key == "toolSummaries"), "{card:?}");
    card
}

async fn open(core: &Core) -> Vec<Question> {
    core.ask::<questions::List>(json!({})).await
}

async fn refuse(core: &Core, card: &Question) {
    let refused = json!({ "threadId": card.thread_id, "questionId": card.id, "optionIds": ["refuse"] });
    core.ask::<questions::Answer>(refused).await;
}

/// How many turns a child and its parent had, and what they were told.
async fn heard(core: &Core, both: [ThreadId; 2]) -> Vec<(usize, usize)> {
    let mut heard = vec![];
    for id in both {
        heard.push((turns(core, id).await.len(), core.messages(id).await.len()));
    }
    heard
}

#[tokio::test]
async fn a_settings_card_outlives_the_subagent_that_asked_and_wakes_nobody() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    for applied in [false, true] {
        let task = format!("{CARD}\n/run boite ask Which-port?\nall is done {applied}");
        let child = spawn(&core, parent, &task).await;
        let card = card(&mut core, child).await;
        // Its result waits for no card, nor does whoever waits for it.
        core.hear::<Finished>(|event| event.0.thread_id == child).await;
        soon("its result is read", async || {
            let team = core.ask::<team::Get>(json!({ "threadId": parent })).await;
            let is_its = |letter: &Letter| letter.origin == Origin::Result && letter.from.thread_id == child;
            team.messages.iter().any(|letter| is_its(letter) && letter.status == LetterStatus::Delivered)
        })
        .await;
        core.rests(parent).await;
        assert_eq!(open(&core).await.iter().map(|left| left.id).collect::<Vec<_>>(), [card.id], "its question closed");
        for (one, expected) in [(None, Settlement::Settled), (Some(child), Settlement::ResultAvailable)] {
            let asked = json!({ "threadId": parent, "agentId": one, "timeoutMs": 20_000 });
            let waited = core.ask::<team::Wait>(asked).await;
            assert_eq!((waited.timed_out, waited.state), (false, expected));
            // Its parent sees that a person has something to say, and that it is not for it to answer.
            let row = waited.agents.iter().find(|row| row.thread.read().unwrap().id == child).unwrap();
            let lines: Vec<_> = row.needs_input.iter().map(|need| need.line(child)).collect();
            assert_eq!(lines, ["  waits for the user: \"brief\"; only the user can answer it, in its conversation"]);
        }
        assert_eq!(core.row(parent).await.subagent_questions[0].thread_id, child);
        assert!(!core.row(child).await.archived);

        // It waits as long as it takes, also under another core.
        core.stop().await;
        core = Core::reopen(&folder, parent).await;
        assert_eq!(open(&core).await.len(), 1);
        assert!(!core.row(child).await.archived);
        let before = heard(&core, [child, parent]).await;
        if applied {
            core.set(json!({ "toolSummaries": true })).await
        } else {
            refuse(&core, &card).await
        }
        soon("the child is put away", async || core.row(child).await.archived).await;
        assert!(open(&core).await.is_empty());
        assert_eq!(heard(&core, [child, parent]).await, before, "applied: {applied}");
        assert!(core.row(parent).await.subagent_questions.is_empty());
        core.stop().await;
        core = Core::reopen(&folder, parent).await;
        assert!(core.row(child).await.archived);
        assert_eq!(heard(&core, [child, parent]).await, before, "applied: {applied}, after a restart");
    }
    core.stop().await;
}

#[tokio::test]
async fn a_subagent_that_has_more_to_do_hears_what_became_of_its_card() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    // In its turn.
    let busy = spawn(&core, parent, &format!("{CARD}\n/hear\nall is done")).await;
    let asked = card(&mut core, busy).await;
    refuse(&core, &asked).await;
    core.hear::<Finished>(|event| event.0.thread_id == busy).await;
    let told = "> brief\n\nrefused: toolSummaries stays false";
    assert_eq!(core.said(busy).await.last().map(String::as_str), Some(told));
    // While what it left running goes on.
    let child = spawn(&core, parent, &format!("{CARD}\n/leave 60000 the build\nstarted")).await;
    let asked = card(&mut core, child).await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    assert!(matches!(core.row(child).await.background_wait, Some(BackgroundWait::Waiting { .. })));
    refuse(&core, &asked).await;
    core.hear::<Started>(|event| event.0.thread_id == child).await;
    assert_eq!(core.said(child).await.last().map(String::as_str), Some(told));
    // Or something else that wakes it later, though its turn failed.
    let child = spawn(&core, parent, &format!("{CARD}\n/wake 600 look again\n/fail No.")).await;
    let asked = card(&mut core, child).await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    let row = core.row(child).await;
    assert!(row.wake.is_some() && row.background_wait.is_none(), "{:?}", row.background_wait);
    refuse(&core, &asked).await;
    core.hear::<Started>(|event| event.0.thread_id == child).await;
    assert_eq!(core.said(child).await.last().map(String::as_str), Some(told));
    core.stop().await;
}

#[tokio::test]
async fn a_run_ends_though_a_step_left_a_settings_card() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let thread = core.thread(&folder).await.id;
    let steps = json!([
        { "id": "ask", "task": format!("{CARD}\nall is done") },
        { "id": "next", "after": ["ask"], "task": "so is this" },
    ]);
    let plan = json!({ "name": "Test", "steps": steps });
    let run: Run = core.ask::<Start>(json!({ "threadId": thread, "plan": plan, "requestId": "1" })).await;
    let run = workflows::when(&mut core, &run, |run| run.delivered).await;
    assert_eq!(run.status, RunStatus::Done);
    core.rests(thread).await;
    let [card] = &open(&core).await[..] else { panic!("the card is still there") };
    let step = card.thread_id;
    assert!(!core.row(step).await.archived);
    let before = heard(&core, [step, thread]).await;
    refuse(&core, card).await;
    soon("the step is put away", async || core.row(step).await.archived).await;
    assert_eq!(heard(&core, [step, thread]).await, before);
    core.stop().await;
}

#[tokio::test]
async fn a_subagent_that_goes_away_takes_its_settings_card_along() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    for gone in ["archive it", "archive its parent", "delete its parent"] {
        let parent = core.thread(&folder).await.id;
        let child = spawn(&core, parent, &format!("{CARD}\nall is done")).await;
        core.hear::<Finished>(|event| event.0.thread_id == parent).await;
        assert_eq!(open(&core).await.len(), 1, "{gone}");
        match gone {
            "archive it" => drop(core.ask::<threads::Archive>(json!({ "threadId": child })).await),
            "archive its parent" => drop(core.ask::<threads::Archive>(json!({ "threadId": parent })).await),
            _ => drop(core.ask::<threads::Remove>(json!({ "threadId": parent })).await),
        }
        assert!(open(&core).await.is_empty(), "{gone}");
    }
    core.stop().await;
}
