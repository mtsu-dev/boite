//! The conversations that a mochi answers for: those a person gives it, and those on its desk.

use crate::{
    core::{Core, Folder, words},
    mochis::{back_later, born, count, snapshot, until, woken},
    team::alone,
};
use api::{
    MochiId, ThreadId,
    activity::ActivityChanged,
    messages::Role,
    mochis::{Entrust, Entrusted, Origin, PutOnDesk},
    providers::SetEnabled,
    questions,
    threads::{Archive, Thread},
    turns::{Finished, Operation, TurnStatus},
};
use serde_json::{Value, json};

/// Asks how it goes, and answers what it is told.
const ASKS: &str = "win\n/ask how?\n/tool look";
const LATER: &str = "UPDATE facts SET at = 0; UPDATE timers SET at = 0 WHERE what LIKE '%Facts%'";

impl Core {
    async fn give(&self, thread: ThreadId, to: Option<MochiId>, objective: &str) -> Option<Entrusted> {
        self.ask::<Entrust>(json!({ "threadId": thread, "agentId": to, "objective": objective })).await
    }

    async fn answers(&mut self, text: &str) {
        let asked = self.hear::<questions::Asked>(|_| true).await.0;
        self.reply(&asked, text).await;
    }

    async fn goal(&mut self, of: ThreadId, wanted: impl Fn(&Value) -> bool) {
        let is_it = |event: &ActivityChanged| event.thread_id == of && wanted(&json!(event.activity)["goal"]);
        self.hear(is_it).await;
    }

    /// How a conversation stands on the desk of a mochi.
    async fn desk(&self, thread: ThreadId) -> Option<Origin> {
        snapshot(self).await.watches.into_iter().find(|watch| watch.thread_id == thread).map(|watch| watch.origin)
    }

    /// What Boite wrote in a conversation.
    async fn lines(&self, thread: ThreadId) -> Vec<String> {
        let said = self.messages(thread).await.into_iter().filter(|message| message.head.role == Role::System);
        said.map(|message| words(&message.parts)).collect()
    }
}

#[tokio::test]
async fn what_is_given_to_a_mochi_goes_on_as_it_would_and_comes_back_to_it() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let refused = core.refused::<Entrust>(json!({ "threadId": own, "agentId": id })).await.message;
    assert!(refused.contains("not a mochi's thread"), "{refused}");

    let given = core.thread(&folder).await.id;
    assert_eq!(core.give(given, Some(id), ASKS).await.unwrap().objective, ASKS);
    assert_eq!(core.desk(given).await, Some(Origin::Entrusted));
    assert!(core.lines(own).await.pop().unwrap().starts_with("The user entrusted "));
    core.answers("Which printer?\n[BOITE_GOAL_BLOCKED]").await;
    let (_, told) = woken(&mut core, own, Operation::Event).await;
    assert!(told.contains("goal blocked") && told.contains("Which printer?"), "{told}");
    assert_eq!(snapshot(&core).await.entrusted.len(), 1, "it may go on");

    core.prompt(given, "The one in the hall.").await;
    core.answers("All pages are out.\n[BOITE_GOAL_COMPLETE]").await;
    let (_, told) = woken(&mut core, own, Operation::Event).await;
    assert!(told.contains("goal done") && told.contains("All pages are out."), "{told}");
    assert!(snapshot(&core).await.entrusted.is_empty());
    assert_eq!(core.desk(given).await, None, "it is over");

    // Its agent, which says what it hears, is told once whose work it does.
    let repeats = core.thread(&folder).await.id;
    core.give(repeats, Some(id), "Count the trays.").await;
    for _ in 0..2 {
        core.hear::<Finished>(|ended| ended.0.thread_id == repeats).await;
    }
    core.give(repeats, None, "").await;
    let read = core.messages(repeats).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert_eq!(read.matches("their agent Pixel (the printer)").count(), 1, "{read}");
    assert!(read.contains("Watch the printer."), "{read}");
    core.stop().await;
}

#[tokio::test]
async fn what_is_taken_back_leaves_the_desk_as_it_was() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let (plain, seen, away) =
        (core.thread(&folder).await.id, core.thread(&folder).await.id, core.thread(&folder).await.id);

    core.give(plain, Some(id), ASKS).await;
    core.answers("not yet").await;
    assert!(core.give(plain, None, "").await.is_none());
    core.goal(plain, Value::is_null).await;
    assert_eq!(core.desk(plain).await, None);

    // Its person had put this one there, and leaves it there.
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": seen, "watched": true })).await;
    core.give(seen, Some(id), ASKS).await;
    core.give(seen, None, "").await;
    assert_eq!(core.desk(seen).await, Some(Origin::Followed));

    core.give(away, Some(id), ASKS).await;
    core.ask::<Archive>(json!({ "threadId": away, "archived": true })).await;
    assert!(snapshot(&core).await.entrusted.is_empty());
    assert_eq!(count(&folder, "SELECT count(*) FROM facts WHERE key LIKE 'goal:%'"), 0, "nobody waits for it");

    // What fails is said, wakes nobody, and may go on.
    let fails = core.thread(&folder).await.id;
    core.give(fails, Some(id), "/fail No paper.").await;
    core.goal(fails, |goal| goal["status"] == "paused").await;
    let said = core.lines(own).await.pop().unwrap();
    assert!(said.starts_with(&format!("Entrusted thread {fails}")) && said.ends_with("goal stopped."), "{said}");
    assert_eq!(snapshot(&core).await.entrusted.len(), 1);

    // So is what cannot go on, because its agent is turned off meanwhile.
    let off = core.thread(&folder).await.id;
    core.give(off, Some(id), ASKS).await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    core.ask::<SetEnabled>(json!({ "providerId": "echo", "enabled": false })).await;
    core.reply(&asked, "not yet").await;
    core.goal(off, |goal| goal["status"] == "paused").await;
    let said = core.lines(own).await.pop().unwrap();
    assert!(said.starts_with(&format!("Entrusted thread {off}")) && said.ends_with("goal stopped."), "{said}");
    core.stop().await;
}

/// The conversations that a mochi hears of are those that a person or its own work put there.
#[tokio::test]
async fn a_desk_waits_for_a_conversation_to_come_to_rest() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await.id;
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": other, "watched": true })).await;
    core.turn(other, "/say The first draft.").await;
    // Its person goes on with it: only what comes last is worth a turn.
    core.prompt(other, "/ask Ready?").await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    core.reply(&asked, "yes").await;
    core.hear::<Finished>(|ended| ended.0.thread_id == other).await;
    let last = core.turn(other, "/say The last draft.").await;
    assert_eq!(last.status, TurnStatus::Done);
    assert_eq!(count(&folder, "SELECT count(*) FROM facts WHERE key LIKE 'turn:%'"), 1);

    let mut core = back_later(core, &folder, LATER).await;
    core.subscribe(own).await;
    until(&mut core, |shown| shown.status[0].today.wakes == 1).await;
    let told = core.messages(own).await.iter().map(|message| words(&message.parts)).collect::<String>();
    let last = |draft: &str| told.contains(&format!("Its final answer: \"{draft}\""));
    assert!(last("The last draft.") && !last("The first draft."), "{told}");
    core.stop().await;
}

/// It writes to a conversation it leads whatever that one allows, and that one is told whose letter it is.
#[tokio::test]
async fn a_mochi_writes_to_what_it_leads() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let other = core.thread(&folder).await;
    core.ask::<PutOnDesk>(json!({ "agentId": id, "watchThreadId": other.id, "watched": true })).await;
    let off = json!({ "mode": "off", "resources": "", "remote": false, "paused": false });
    core.ask::<api::talk::Configure>(json!({ "threadId": other.id, "config": off })).await;
    core.prompt(own, &format!("/run boite send {} 'Then print again.'", other.id)).await;
    core.hear::<Finished>(|ended| ended.0.thread_id == other.id).await;
    let read = core.messages(other.id).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(read.contains("These come from a mochi of the user's") && read.contains("Then print again."), "{read}");
    let shown = serde_json::from_value::<Thread>(core.open(other.id).await).unwrap();
    assert!(!shown.archived);

    // Another mochi is not its to lead.
    let (_, ada) = born(&mut core, &folder, "Ada").await;
    core.ask::<api::talk::Configure>(json!({ "threadId": ada, "config": off })).await;
    let said = core.answer(own, &format!("/run boite send {ada} Print")).await;
    assert!(said.contains("coordination is disabled"), "{said}");
    core.stop().await;
}
