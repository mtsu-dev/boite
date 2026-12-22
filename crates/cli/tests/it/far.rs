//! Children that work on another machine of the group. What a parent sees of one also has to hold with the Boite that
//! this one takes over from at either end, where it is installed.

use crate::{
    core::{Core, Folder, words},
    group::{AsItIs, join},
    team::alone,
    workspace::{ask, refused},
};
use api::{
    ThreadId,
    agent::SpawnThread,
    messages::{Message, Role},
    questions,
    settings::{self, SettingAsk},
    team::{self, Child, Need},
    threads::{self, Thread, ThreadParams, ThreadStatus},
    turns::{Finished, TurnStatus},
};
use serde_json::{Value, json};

/// A conversation of one machine, and the other machine of its group, which lets this one have work done there.
struct Far {
    near: Core,
    far: Core,
    parent: ThreadId,
    machine: String,
}

async fn far(mut near: Core, mut far: Core, folders: &[Folder; 2]) -> Far {
    let (_, machine) = join(&mut near, &mut far).await;
    let parent = near.thread(&folders[0]).await.id;
    far.thread(&folders[1]).await;
    Far { near, far, parent, machine }
}

impl Far {
    fn task(&self, task: &str) -> Value {
        json!({ "threadId": self.parent, "task": task, "title": "Shed", "requestId": task, "machine": self.machine })
    }

    async fn spawn(&self, task: &str) -> ThreadId {
        id(&ask::<team::Spawn>(&self.near, self.task(task)).await)
    }

    async fn let_in(&self) {
        ask::<settings::Set>(&self.far, json!({ "groupThreads": true })).await;
    }

    /// The agent asks its person to let this machine in there, on a card that closes once that is done.
    async fn ask_in(&mut self) {
        let turn = self.near.prompt(self.parent, "I paint").await.id;
        self.near.finished(turn).await;
        let card = json!({ "threadId": self.parent, "reason": "The printer is there", "key": "groupThreads",
                           "value": true, "machine": self.machine });
        let asked = ask::<settings::Request>(&self.near, card.clone()).await;
        let SettingAsk::Change { previous, machine, .. } = asked.setting else { panic!("{:?}", asked.setting) };
        assert_eq!((previous, machine.unwrap().core_id), (json!(false), self.machine.clone()));
        let why = refused::<settings::Request>(&self.near, card).await.message;
        assert!(why.contains("already"), "{why}");
        self.let_in().await;
        let closed = self.near.hear::<questions::Answered>(|event| event.question_id == asked.question_id).await;
        assert_eq!(closed.answer.unwrap().option_ids, ["applied"]);
        self.woken("applied: groupThreads is now true on ").await;
    }

    async fn team(&self) -> Value {
        ask::<AsItIs<team::Get>>(&self.near, json!({ "threadId": self.parent })).await
    }

    /// A child once its parent sees it as it should be.
    async fn child(&mut self, child: ThreadId, wanted: impl Fn(&Child) -> bool) -> Child {
        loop {
            let agents: Vec<Child> = serde_json::from_value(self.team().await["agents"].take()).unwrap();
            if let Some(child) = agents.into_iter().find(|it| id(it) == child && wanted(it)) {
                return child;
            }
            let parent = self.parent;
            self.near.hear::<team::Changed>(|event| event.thread_id == parent).await;
        }
    }

    /// The agent of the parent was woken and read some words, whatever it makes of them.
    async fn woken(&mut self, by: &str) {
        let parent = self.parent;
        let has_said = |message: &Message| message.head.role == Role::Assistant && words(&message.parts).contains(by);
        while !self.near.first_messages(parent).await.iter().any(has_said) {
            self.near.hear::<threads::Updated>(|event| event.0.read().unwrap().id == parent).await;
        }
    }

    /// How often something was said to the parent.
    async fn told(&self, words: &str) -> usize {
        let team = self.team().await;
        let letters = team["messages"].as_array().unwrap().iter();
        letters.filter(|letter| letter["text"].as_str().unwrap().contains(words)).count()
    }
}

fn id(child: &Child) -> ThreadId {
    child.thread.read().unwrap().id
}

fn is_over(child: &Child) -> bool {
    child.last_turn.as_ref().is_some_and(|turn| turn.finished_at.is_some()) && child.result_ref.is_some()
}

fn status(child: &Child) -> Option<TurnStatus> {
    child.last_turn.as_ref().map(|turn| turn.status)
}

/// A child is given work, asks, is answered, says what it found, and is stopped.
///
/// What it is to do is in brackets, which the test agent of either Boite knows.
async fn live(mut it: Far) {
    let why = refused::<team::Spawn>(&it.near, it.task("x")).await.message;
    assert!(why.contains("does not let the other machines of its group"), "{why}");
    it.ask_in().await;
    let first = it.spawn("[question] The shed is blue").await;
    let child = it.child(first, |child| !child.needs_input.is_empty()).await;
    assert!(matches!(&child.needs_input[0], Need::Question { text, .. } if text.starts_with("Which shape")));
    assert_eq!(child.machine.as_ref().map(|machine| &machine.core_id), Some(&it.machine));
    let row = it.near.open(it.parent).await;
    let asking = &row["subagentQuestions"][0];
    assert_eq!((&asking["threadId"], &asking["machine"]["coreId"]), (&json!(first), &json!(it.machine)));
    assert_eq!(it.spawn("[question] The shed is blue").await, first, "the same request is one child");

    let words = json!({ "threadId": it.parent, "toThreadId": first, "text": "short", "requestId": "1" });
    let letter = ask::<team::Send>(&it.near, words.clone()).await;
    assert!(letter.answered.is_some());
    assert_eq!(ask::<team::Send>(&it.near, words).await.id, letter.id);
    let child = it.child(first, is_over).await;
    let result = child.result.as_ref().unwrap();
    assert!(result.contains("answered short") && result.contains("The shed is blue"), "{result}");
    let mut page = json!({ "threadId": it.parent, "agentId": first, "turnId": child.result_ref.unwrap().turn_id });
    let whole = ask::<team::ReadResult>(&it.near, page.clone()).await.text;
    assert!(whole.contains("The shed is blue"), "{whole}");
    (page["offset"], page["limit"]) = (json!(4), json!(3));
    let page = ask::<team::ReadResult>(&it.near, page).await;
    assert_eq!((page.text, page.next_offset), (whole.chars().skip(4).take(3).collect(), Some(7)));
    while it.told("The shed is blue").await != 1 {
        let parent = it.parent;
        it.near.hear::<team::Changed>(|event| event.thread_id == parent).await;
    }

    // It goes on when it is written to, and a person has to allow what it asks for.
    let words = json!({ "threadId": it.parent, "toThreadId": first, "text": "[permission]", "requestId": "2" });
    ask::<team::Send>(&it.near, words).await;
    let is_waiting = |child: &Child| matches!(child.needs_input.first(), Some(Need::Permission { .. }));
    it.child(first, is_waiting).await;
    let stopped = ask::<team::StopTeam>(&it.near, json!({ "threadId": it.parent, "agentId": first })).await;
    assert_eq!(stopped.stopped, 1);
    let child = it.child(first, |child| status(child) == Some(TurnStatus::Stopped)).await;
    assert!(child.needs_input.is_empty());

    // It is put away with its parent.
    ask::<threads::Archive>(&it.near, json!({ "threadId": it.parent })).await;
    let is_away = |thread: Thread| thread.id == first && thread.archived;
    it.far.hear::<threads::Updated>(|event| is_away(event.0.read().unwrap())).await;
}

#[tokio::test]
async fn a_child_works_on_another_machine() {
    let folders = [Folder::new(), Folder::new()];
    let it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    live(it).await;
}

#[tokio::test]
async fn a_child_works_on_a_machine_that_did_not_change_yet() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[1]).await else { return };
    live(far(alone(&folders[0]).await, shipped, &folders).await).await;
}

#[tokio::test]
async fn a_machine_that_did_not_change_yet_has_a_child_here() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[0]).await else { return };
    live(far(shipped, alone(&folders[1]).await, &folders).await).await;
}

/// An agent starts a conversation there that is no child, and hears its first answer.
#[tokio::test]
async fn a_conversation_is_started_on_another_machine() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    for core in [&it.near, &it.far] {
        ask::<settings::Set>(core, json!({ "coordinationReach": "group" })).await;
    }
    let fast = json!({ "threadId": it.parent, "model": "echo", "speed": "fast" });
    ask::<threads::Update>(&it.near, fast).await;
    let new = json!({ "threadId": it.parent, "project": "project", "prompt": "The shed is blue", "requestId": "1",
                      "machine": it.machine });
    let why = refused::<SpawnThread>(&it.near, new.clone()).await.message;
    assert!(why.contains("does not let the other machines of its group start threads there"), "{why}");
    it.let_in().await;
    let card = format!("/run boite settings request groupBots true --machine {} --why mochis", &it.machine[..8]);
    let turn = it.near.prompt(it.parent, &card).await.id;
    it.near.finished(turn).await;
    let said: String = it.near.messages(it.parent).await.iter().map(|message| words(&message.parts)).collect();
    assert!(said.contains("\nchange: groupBots false -> true on "), "{said}");
    let started = ask::<SpawnThread>(&it.near, new.clone()).await;
    let Thread { id, speed, .. } = started.thread.read().unwrap();
    assert_eq!((&started.address.core_id, started.address.thread_id), (&it.machine, id));
    assert_eq!(speed.as_deref(), Some("fast"), "as fast as the one that started it");
    assert_eq!(ask::<SpawnThread>(&it.near, new).await.address, started.address, "the same request is one of them");
    it.woken("The shed is blue").await;
    let said = it.near.messages(it.parent).await;
    let notes = said.iter().filter(|message| words(&message.parts).starts_with("Started thread")).count();
    assert_eq!(notes, 1);
    let brief = it.far.open(id).await.to_string();
    assert!(brief.contains("another machine of the user's"), "{brief}");
}

/// Whatever is off at whatever moment, there is one child for one request, and its parent hears each thing once.
#[tokio::test]
async fn what_a_machine_missed_waits_for_it() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;

    // The machine of the parent ends before it has the answer to its start, and its child ends meanwhile.
    let child = it.spawn("/pause 1000\n/say The shed is blue").await;
    it.near.crash().await;
    it.far.call::<threads::Subscribe>(ThreadParams { thread_id: child }).await;
    it.far.hear::<Finished>(|event| event.0.thread_id == child).await;
    let unheard = "UPDATE away SET data = json_set(data, '$.child', NULL, '$.state', NULL, '$.at', 0)";
    folders[0].journal().execute(unheard, []).unwrap();
    it.near = Core::start(&folders[0]).await;
    it.near.call::<threads::Subscribe>(ThreadParams { thread_id: it.parent }).await;
    let found = it.child(child, is_over).await;
    assert_eq!(found.result.as_deref().map(str::trim), Some("The shed is blue"));
    assert_eq!(it.spawn("/pause 1000\n/say The shed is blue").await, child);
    it.woken("The shed is blue").await;

    // A machine that is off starts nothing, and hears of a stop once it is back.
    let busy = it.spawn("/allow rest\nall is done").await;
    it.child(busy, |child| !child.needs_input.is_empty()).await;
    let never = it.task("never");
    it.far.crash().await;
    let why = refused::<team::Spawn>(&it.near, never).await.message;
    assert!(why.contains("does not answer"), "{why}");
    let stopped = ask::<team::StopTeam>(&it.near, json!({ "threadId": it.parent })).await;
    assert_eq!(stopped.stopped, 1);
    it.far = Core::start(&folders[1]).await;
    let over = it.child(busy, |child| child.last_turn.as_ref().is_some_and(|turn| turn.finished_at.is_some())).await;
    assert_ne!(over.thread.read().unwrap().status, ThreadStatus::Waiting);
    let children = ask::<threads::List>(&it.far, json!({ "includeArchived": true })).await;
    let children: Vec<Value> = serde_json::from_str(children.text()).unwrap();
    assert_eq!(children.len(), 3, "its own conversation and the two children");
    assert_eq!(it.told("The shed is blue").await, 1);
}
