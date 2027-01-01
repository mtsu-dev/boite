//! Children that work on another machine of the group. What a parent sees of one also has to hold with the Boite that
//! this one takes over from at either end, where it is installed.

mod limits;
mod projects;
mod steps;

use crate::{
    core::{Core, Folder, PIXEL, holds, repository, slow_look, soon, words},
    group::{AsItIs, join},
    team::{alone, only_echo, spawn},
};
use api::{
    ThreadId,
    agent::{self, SpawnThread},
    messages::{Message, Role},
    moves, providers, questions,
    settings::{self, SettingAsk},
    talk,
    team::{self, Child, Need},
    threads::{self, Thread, ThreadStatus},
    turns::{Finished, TurnStatus},
    usage,
};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

/// A conversation of one machine, and the other machine of its group, which lets this one have work done there.
pub struct Far {
    pub near: Core,
    pub far: Core,
    pub parent: ThreadId,
    pub machine: String,
}

pub async fn far(mut near: Core, mut far: Core, folders: &[Folder; 2]) -> Far {
    let (_, machine) = join(&mut near, &mut far).await;
    let parent = near.thread(&folders[0]).await.id;
    far.thread(&folders[1]).await;
    Far { near, far, parent, machine }
}

impl Far {
    fn task(&self, task: &str) -> Value {
        json!({ "threadId": self.parent, "task": task, "title": "Shed", "requestId": task, "machine": self.machine })
    }

    pub async fn spawn(&self, task: &str) -> ThreadId {
        id(&self.near.ask::<team::Spawn>(self.task(task)).await)
    }

    pub async fn let_in(&self) {
        self.far.ask::<settings::Set>(json!({ "groupThreads": true })).await;
    }

    /// The agent asks its person to let this machine in there, on a card that closes once that is done.
    async fn ask_in(&mut self) {
        self.near.turn(self.parent, "I paint").await;
        let card = json!({ "threadId": self.parent, "reason": "The printer is there", "key": "groupThreads",
                           "value": true, "machine": self.machine });
        let asked = self.near.ask::<settings::Request>(card.clone()).await;
        let SettingAsk::Change { previous, machine, .. } = asked.setting else { panic!("{:?}", asked.setting) };
        assert_eq!((previous, machine.unwrap().core_id), (json!(false), self.machine.clone()));
        let why = self.near.refused::<settings::Request>(card).await.message;
        assert!(why.contains("already"), "{why}");
        self.let_in().await;
        let closed = self.near.hear::<questions::Answered>(|event| event.question_id == asked.question_id).await;
        assert_eq!(closed.answer.unwrap().option_ids, ["applied"]);
        self.woken("applied: groupThreads is now true on ").await;
    }

    async fn team(&self) -> Value {
        self.near.ask::<AsItIs<team::Get>>(json!({ "threadId": self.parent })).await
    }

    /// A child once its parent sees it as it should be.
    pub async fn child(&mut self, child: ThreadId, wanted: impl Fn(&Child) -> bool) -> Child {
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

pub fn is_over(child: &Child) -> bool {
    child.last_turn.as_ref().is_some_and(|turn| turn.finished_at.is_some()) && child.result_ref.is_some()
}

pub fn status(child: &Child) -> Option<TurnStatus> {
    child.last_turn.as_ref().map(|turn| turn.status)
}

/// A child is given work, asks, is answered, says what it found, and is stopped.
///
/// What it is to do is in brackets, which the test agent of either Boite knows.
async fn live(mut it: Far) {
    let why = it.near.refused::<team::Spawn>(it.task("x")).await.message;
    assert!(why.contains("does not let the other machines of its group"), "{why}");
    it.ask_in().await;
    let first = it.spawn("[question] The shed is blue").await;
    let child = it.child(first, |child| !child.needs_input.is_empty()).await;
    assert_eq!(it.far.open(first).await["incognitoParent"], false, "its machine may tell others of it");
    assert!(matches!(&child.needs_input[0], Need::Question { text, .. } if text.starts_with("Which shape")));
    assert_eq!(child.machine.as_ref().map(|machine| &machine.core_id), Some(&it.machine));
    let row = it.near.open(it.parent).await;
    let asking = &row["subagentQuestions"][0];
    assert_eq!((&asking["threadId"], &asking["machine"]["coreId"]), (&json!(first), &json!(it.machine)));
    assert_eq!(it.spawn("[question] The shed is blue").await, first, "the same request is one child");

    let words = json!({ "threadId": it.parent, "toThreadId": first, "text": "short", "requestId": "1" });
    let letter = it.near.ask::<team::Send>(words.clone()).await;
    assert!(letter.answered.is_some());
    assert_eq!(it.near.ask::<team::Send>(words).await.id, letter.id);
    let child = it.child(first, is_over).await;
    let result = child.result.as_ref().unwrap();
    assert!(result.contains("answered short") && result.contains("The shed is blue"), "{result}");
    let mut page = json!({ "threadId": it.parent, "agentId": first, "turnId": child.result_ref.unwrap().turn_id });
    let whole = it.near.ask::<team::ReadResult>(page.clone()).await.text;
    assert!(whole.contains("The shed is blue"), "{whole}");
    (page["offset"], page["limit"]) = (json!(4), json!(3));
    let page = it.near.ask::<team::ReadResult>(page).await;
    assert_eq!((page.text, page.next_offset), (whole.chars().skip(4).take(3).collect(), Some(7)));
    while it.told("The shed is blue").await != 1 {
        let parent = it.parent;
        it.near.hear::<team::Changed>(|event| event.thread_id == parent).await;
    }

    // It goes on when it is written to, and a person has to allow what it asks for.
    let words = json!({ "threadId": it.parent, "toThreadId": first, "text": "[permission]", "requestId": "2" });
    it.near.ask::<team::Send>(words).await;
    let is_waiting = |child: &Child| matches!(child.needs_input.first(), Some(Need::Permission { .. }));
    it.child(first, is_waiting).await;
    let stopped = it.near.ask::<team::StopTeam>(json!({ "threadId": it.parent, "agentId": first })).await;
    assert_eq!(stopped.stopped, 1);
    let child = it.child(first, |child| status(child) == Some(TurnStatus::Stopped)).await;
    assert!(child.needs_input.is_empty());

    // It is put away with its parent.
    it.near.ask::<threads::Archive>(json!({ "threadId": it.parent })).await;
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

/// One that waits for an answer is still at work, and only the last that is told of that is news.
#[tokio::test]
async fn a_parent_reads_last_where_a_child_elsewhere_stands() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    // While another one works, the parent reads what it is told of them together.
    spawn(&it.near, it.parent, "/pause 120000").await;
    let child = it.spawn("/compact\n/compact\n/pause 500\n/compact\n/compact\n/pause 500\n/allow rest").await;
    it.child(child, |child| !child.needs_input.is_empty()).await;
    let team = it.team().await;
    let status = |times: &str| {
        let letters = team["messages"].as_array().unwrap();
        let told = letters.iter().find(|letter| letter["text"].as_str().unwrap().contains(times));
        told.unwrap_or_else(|| panic!("nothing of {times} in {letters:?}"))["status"].clone()
    };
    assert_eq!([status("summed up 2 times"), status("summed up 4 times")], ["expired", "received"]);
}

/// Its parent stopped its whole team once: that was about what the child was at then.
#[tokio::test]
async fn a_child_elsewhere_that_goes_on_after_a_stop_tells_where_it_stands() {
    let folders = [Folder::new(), Folder::new()];
    let it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let child = it.spawn("/allow rest").await;
    soon("it works", async || it.far.row(child).await.status == ThreadStatus::Waiting).await;
    it.near.ask::<AsItIs<team::StopTeam>>(json!({ "threadId": it.parent })).await;
    soon("it rests", async || it.far.row(child).await.status == ThreadStatus::Idle).await;
    it.far.prompt(child, "/compact\n/say half\n/compact\n/allow rest").await;
    soon("its parent is told", async || it.told("summed up 2 times").await == 1).await;
}

/// Its machine says that its turn is over before it knows what became of the worktree.
#[tokio::test]
async fn a_result_waits_for_a_worktree_on_another_machine() {
    let folders = [Folder::new(), Folder::new()];
    let project = repository(&folders[1]);
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let mut task = it.task("/allow rest\n/say the one apart");
    task["worktree"] = json!(true);
    let apart = id(&it.near.ask::<team::Spawn>(task).await);
    let parent = it.parent;
    let asks = it.child(apart, |child| !child.needs_input.is_empty()).await;
    let Need::Permission { id: asked, .. } = &asks.needs_input[0] else { panic!("{:?}", asks.needs_input) };
    let seen = slow_look(&project, Path::new(&it.far.row(apart).await.cwd));
    it.far.allow(asked.parse().unwrap()).await;
    it.child(apart, is_over).await;
    let quick = spawn(&it.near, parent, "the quick one").await;
    it.near.hear::<Finished>(|event| event.0.thread_id == quick).await;
    assert_eq!(it.told("the quick one").await, 1);
    assert!(it.near.messages(parent).await.is_empty(), "it waits for the other one");

    fs::write(seen, "").unwrap();
    it.near.hear::<Finished>(|event| event.0.thread_id == parent).await;
    holds(&it.near.last_words(parent).await, &["the quick one", "the one apart"]);
}

/// The branch it names is in no repository here.
#[tokio::test]
async fn a_parent_reads_on_which_machine_the_work_is() {
    let folders = [Folder::new(), Folder::new()];
    folders.iter().for_each(|folder| drop(repository(folder)));
    let names = ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"];
    let there = Core::start_with(&folders[1], names.map(|name| (name, "ada@example.com".to_string()))).await;
    only_echo(&there).await;
    let mut it = far(alone(&folders[0]).await, there, &folders).await;
    it.let_in().await;
    let mut task = it.task("/told the gate\n/run git commit --allow-empty -q -m kept");
    task["worktree"] = json!(true);
    let child = id(&it.near.ask::<team::Spawn>(task).await);
    while it.told(", where the branch stays.").await != 1 {
        let parent = it.parent;
        it.near.hear::<team::Changed>(|event| event.thread_id == parent).await;
    }
    // It is told what it is with its task, and by its instructions.
    let mut answers = it.far.messages(child).await.into_iter().filter(|message| message.head.role == Role::Assistant);
    let told = words(&answers.next().unwrap().parts);
    let role = format!("You are a Boite subagent for parent agent {} on ", it.parent);
    assert_eq!(
        (told.matches(&role).count(), told.matches("the branch stays on this machine").count()),
        (2, 2),
        "{told}"
    );
}

/// An agent starts a conversation there that is no child, and hears its first answer.
#[tokio::test]
async fn a_conversation_is_started_on_another_machine() {
    let folders = [Folder::new(), Folder::new()];
    folders[0].offers("swift", &["one", "other"]);
    folders[1].offers("swift", &["one"]);
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    for core in [&it.near, &it.far] {
        core.ask::<settings::Set>(json!({ "coordinationReach": "group" })).await;
        core.ask::<providers::SetEnabled>(json!({ "providerId": "swift", "enabled": true })).await;
    }
    it.parent = it.near.thread_with(&folders[0], "swift").await.id;
    it.near.change(it.parent, json!({ "model": "one", "speed": "fast" })).await;
    let new = json!({ "threadId": it.parent, "project": "project", "prompt": "The shed is blue", "requestId": "1",
                      "machine": it.machine });
    let why = it.near.refused::<SpawnThread>(new.clone()).await.message;
    assert!(why.contains("does not let the other machines of its group start threads there"), "{why}");
    it.let_in().await;
    let card = format!("/run boite settings request groupBots true --machine {} --why mochis", &it.machine[..8]);
    it.near.turn(it.parent, &card).await;
    let said: String = it.near.messages(it.parent).await.iter().map(|message| words(&message.parts)).collect();
    assert!(said.contains("\nchange: groupBots false -> true on "), "{said}");
    let started = it.near.ask::<SpawnThread>(new.clone()).await;
    let Thread { id, speed, .. } = started.thread.read().unwrap();
    assert_eq!((&started.address.core_id, &started.address.thread_id), (&it.machine, &id.into()));
    assert_eq!(speed.as_deref(), Some("fast"), "as fast as the one that started it");
    assert_eq!(it.near.ask::<SpawnThread>(new).await.address, started.address, "the same request is one of them");
    it.woken("The shed is blue").await;
    let said = it.near.messages(it.parent).await;
    let notes = said.iter().filter(|message| words(&message.parts).starts_with("Started thread")).count();
    assert_eq!(notes, 1);
    let brief = it.far.open(id).await.to_string();
    assert!(brief.contains("another machine of the user's"), "{brief}");

    // The other machine does not have what this one works on now.
    it.near.change(it.parent, json!({ "model": "other" })).await;
    let new = json!({ "threadId": it.parent, "project": "project", "prompt": "The shed is red", "requestId": "2",
                      "machine": it.machine });
    let started = it.near.ask::<SpawnThread>(new).await.thread.read().unwrap();
    assert_eq!((started.provider_id.as_str(), started.model.as_deref()), ("swift", Some("one")));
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
    it.far.subscribe(child).await;
    it.far.hear::<Finished>(|event| event.0.thread_id == child).await;
    let unheard = "UPDATE away SET data = json_set(data, '$.child', NULL, '$.state', NULL, '$.at', 0)";
    folders[0].journal().execute(unheard, []).unwrap();
    it.near = Core::start(&folders[0]).await;
    it.near.subscribe(it.parent).await;
    let found = it.child(child, is_over).await;
    assert_eq!(found.result.as_deref().map(str::trim), Some("The shed is blue"));
    assert_eq!(it.spawn("/pause 1000\n/say The shed is blue").await, child);
    it.woken("The shed is blue").await;

    // A machine that is off starts nothing, and hears of a stop once it is back.
    let busy = it.spawn("/allow rest\nall is done").await;
    it.child(busy, |child| !child.needs_input.is_empty()).await;
    let never = it.task("never");
    it.far.crash().await;
    let why = it.near.refused::<team::Spawn>(never).await.message;
    assert!(why.contains("does not answer"), "{why}");
    let stopped = it.near.ask::<team::StopTeam>(json!({ "threadId": it.parent })).await;
    // Whether that machine was known to be off by then or not.
    assert_eq!(stopped.stopped + stopped.pending.unwrap_or(0), 1);
    it.far = Core::start(&folders[1]).await;
    let over = it.child(busy, |child| child.last_turn.as_ref().is_some_and(|turn| turn.finished_at.is_some())).await;
    assert_ne!(over.thread.read().unwrap().status, ThreadStatus::Waiting);
    let children = it.far.ask::<threads::List>(json!({ "includeArchived": true })).await;
    let children: Vec<Value> = serde_json::from_str(children.text()).unwrap();
    assert_eq!(children.len(), 3, "its own conversation and the two children");
    assert_eq!(it.told("The shed is blue").await, 1);
}

/// It is its parent's there too: nobody else brings it back, or has another do so, and what it draws stays there.
#[tokio::test]
async fn a_child_from_another_machine_is_a_child_here() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    fs::write(folders[1].path().join("project/shed.png"), BASE64.decode(PIXEL).unwrap()).unwrap();
    let child = it.spawn("/say ![The shed](shed.png)").await;
    it.child(child, is_over).await;
    let row = it.far.open(child).await;
    let parts: Vec<_> =
        row["messages"].as_array().unwrap().iter().flat_map(|it| it["parts"].as_array().unwrap()).collect();
    assert!(parts.iter().any(|part| part["text"].as_str().is_some_and(|text| text.contains("![The shed](shed.png)"))));
    assert!(parts.iter().all(|part| part["type"] != "artifact"), "{parts:?}");

    let own = it.far.thread(&folders[1]).await.id;
    for (from, put_away) in [(child, own), (own, child)] {
        it.far.ask::<threads::Archive>(json!({ "threadId": put_away })).await;
        let found = it.far.ask::<talk::ListArchived>(json!({ "threadId": from })).await;
        assert!(found.iter().all(|one| one.id != put_away));
        it.far.refused::<talk::Unarchive>(json!({ "threadId": from, "target": put_away })).await;
        it.far.ask::<threads::Archive>(json!({ "threadId": put_away, "archived": false })).await;
    }
    let project = json!({ "threadId": child, "path": folders[1].path() });
    let why = it.far.refused::<agent::AddProject>(project).await.message;
    assert!(why.contains("a delegated agent or workflow step cannot add projects; ask its parent"), "{why}");
    let model = json!({ "threadId": own, "target": child, "model": "echo/echo" });
    it.far.refused::<agent::SetModel>(model).await;

    // A parent writes to it as often as it needs to, unlike to a child of its own machine.
    let words =
        |id: &str| json!({ "threadId": it.parent, "toThreadId": child, "text": "And the door?", "requestId": id });
    it.near.ask::<team::Send>(words("first")).await;
    let many = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100)
        INSERT INTO letters (data) SELECT json_set(data, '$.id', 'copy' || i) FROM n, letters
         WHERE data ->> 'text' = 'And the door?'";
    it.near.crash().await;
    assert_eq!(folders[0].journal().execute(many, []).unwrap(), 100);
    it.near = Core::start(&folders[0]).await;
    it.near.ask::<team::Send>(words("last")).await;
}

/// What a child finds comes back to where its parent was, so neither of them goes to another machine meanwhile.
#[tokio::test]
async fn nobody_moves_a_child_or_what_waits_for_one() {
    let folders = [Folder::new(), Folder::new()];
    let mut it = far(alone(&folders[0]).await, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    let child = it.spawn("/allow rest").await;
    it.child(child, |child| !child.needs_input.is_empty()).await;
    let why = it.far.refused::<moves::Machines>(json!({ "threadId": child })).await.message;
    assert!(why.contains("Only an active project conversation"), "{why}");

    let to = json!({ "threadId": it.parent, "coreId": it.machine, "projectId": "any" });
    let asked = it.near.ask::<moves::ToMachine>(to).await;
    let mut moved = json!(asked.read().unwrap().machine_move);
    while moved["status"] == "waiting" {
        it.near.hear::<threads::Updated>(|event| event.0.read().unwrap().id == it.parent).await;
        moved = it.near.open(it.parent).await["machineMove"].take();
    }
    assert!(moved["reason"].as_str().unwrap().contains("Stop the background work, subagents"), "{moved}");
}

/// Nobody hears of what a private conversation has done, wherever it has it done. What it had done stays when it leaves.
#[tokio::test]
async fn a_private_conversation_has_a_private_child() {
    let folders = [Folder::new(), Folder::new()];
    let drafts = folders[0].path().join("drafts").to_string_lossy().into_owned();
    let near = Core::start_with(&folders[0], [("BOITE_DRAFTS_DIR", drafts)]).await;
    only_echo(&near).await;
    let mut it = far(near, alone(&folders[1]).await, &folders).await;
    it.let_in().await;
    it.parent = it.near.incognito("echo").await.id;
    let mut task = it.task("The shed is blue");
    task["project"] = json!("project");
    let child = id(&it.near.ask::<team::Spawn>(task).await);
    let row = it.far.row(child).await;
    assert_eq!((row.incognito, row.incognito_parent), (false, true));
    it.child(child, is_over).await;
    let edges = [row.created_at - Duration::from_secs(60), row.created_at + Duration::from_secs(3600)];
    let past = it.far.ask::<AsItIs<usage::History>>(json!({ "edges": edges })).await;
    assert_eq!(past["incognito"]["inputTokens"], past["rows"][0]["usage"]["inputTokens"], "{past}");
}
