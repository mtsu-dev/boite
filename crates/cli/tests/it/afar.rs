//! A mochi that looks after the projects of another machine of its group, for as long as the owner of that one lets it.
//! Either of the two may be the Boite that this one takes over from.

mod children;
#[cfg(unix)]
mod merged;

use crate::{
    core::{Core, soon, words},
    group::AsItIs,
    mochis::{born, count, snapshot, until},
    mochis_passes::{apart, run},
    moves::Machine,
};
use api::{
    ThreadId,
    agent::SpawnThread,
    messages::Role,
    mochis::{Origin, PutOnDesk, Snapshot, Watch, WatchState},
    projects, questions,
    residents::{self, Act, Answer, List, Read, Row, View},
    routines, settings, threads, turns,
};
use serde_json::{Value, json};

const CLOSED: &str = "does not let the mochis of the other machines of its group look after its projects";

/// A mochi on one machine, and a conversation in the project of another one.
struct Pair {
    near: Machine,
    far: Machine,
    mochi: api::MochiId,
    /// The conversation of the mochi, and the one there.
    own: ThreadId,
    other: ThreadId,
}

impl Pair {
    async fn new(near: bool, far: bool) -> Option<Self> {
        let (mut near, mut far) = (Machine::start(near).await?, Machine::start(far).await?);
        (near.id, far.id) = crate::group::join(&mut near.core, &mut far.core).await;
        let (mochi, own) = born(&mut near.core, &near.folder, "Ada").await;
        let other = far.core.thread(&far.folder).await.id;
        far.core.subscribe(other).await;
        Some(Self { near, far, mochi, own, other })
    }

    async fn lets(&self, is_open: bool) {
        self.far.core.ask::<settings::Set>(json!({ "groupBots": is_open })).await;
    }

    /// What the mochi asks of a conversation there, with `more` of it.
    fn on(&self, target: ThreadId, more: Value) -> Value {
        let mut asked = json!({ "threadId": self.own, "machine": self.far.id, "target": target });
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        asked
    }

    async fn act(&self, target: ThreadId, more: Value) -> Row {
        self.near.core.ask::<Act>(self.on(target, more)).await.thread
    }

    async fn listed(&self) -> Vec<Row> {
        self.near.core.ask::<List>(json!({ "threadId": self.own, "machine": self.far.id })).await
    }

    async fn put(&self, target: ThreadId, watched: bool) -> Option<Watch> {
        let asked =
            json!({ "agentId": self.mochi, "watchThreadId": target, "watched": watched, "machine": self.far.id });
        self.near.core.ask::<PutOnDesk>(asked).await
    }

    /// The desk of the mochi, once what is there of the other machine is so.
    async fn desk(&mut self, is_so: impl Fn(&Watch) -> bool) -> Watch {
        let is_so = |watch: &&Watch| watch.machine.is_some() && is_so(watch);
        let shown = until(&mut self.near.core, |shown: &Snapshot| shown.watches.iter().any(|it| is_so(&it))).await;
        shown.watches.iter().find(is_so).unwrap().clone()
    }

    async fn started(&self, prompt: &str, request: &str) -> Value {
        let asked = json!({ "threadId": self.own, "machine": self.far.id, "project": "project", "prompt": prompt,
            "requestId": request });
        self.near.core.ask::<AsItIs<SpawnThread>>(asked).await
    }

    /// All that the conversation of the mochi was told.
    async fn told(&self) -> String {
        self.near.core.messages(self.own).await.iter().map(|message| words(&message.parts)).collect()
    }
}

async fn drives(near: bool, far: bool) {
    let Some(mut pair) = Pair::new(near, far).await else { return };
    let (other, there) = (pair.other, pair.far.id.clone());
    let why = pair.near.core.refused::<List>(json!({ "threadId": pair.own, "machine": there })).await;
    assert!(why.message.contains(CLOSED), "{}", why.message);

    pair.lets(true).await;
    let own = json!({ "threadId": pair.own });
    soon("the projects there are its own", async || {
        let shown = pair.near.core.ask::<View>(own.clone()).await.projects;
        shown.iter().any(|project| project.machine.is_some() && project.name.ends_with("/project"))
    })
    .await;
    let row = pair.listed().await.into_iter().find(|row| row.id == other).expect("it is listed");
    assert_eq!((row.machine.is_some(), row.project.as_deref()), (true, Some("project")));

    let watch = pair.put(other, true).await.unwrap();
    assert_eq!((watch.origin, watch.project_id.unwrap().starts_with(&there)), (Origin::Followed, true));
    let said = pair.on(other, json!({ "text": "/say The ink is dry.", "requestId": "first-words" }));
    let sent = pair.near.core.ask::<AsItIs<residents::Send>>(said.clone()).await;
    let again = pair.near.core.ask::<AsItIs<residents::Send>>(said).await;
    assert_eq!(sent["id"], again["id"], "the same request is the same letter");
    pair.far.core.next_end(other).await;
    let heard = words(&pair.far.core.first_messages(other).await[0].parts);
    assert!(heard.contains("The ink is dry") && heard.contains("Ada"), "{heard}");
    pair.desk(|watch| watch.state == WatchState::Idle && watch.last_activity_at > row.updated_at).await;

    let asked = pair.far.core.prompt(other, "[question]").await;
    let question = pair.far.core.hear::<questions::Asked>(|_| true).await.0;
    pair.desk(|watch| watch.state == WatchState::NeedsYou).await;
    let shown = pair.near.core.ask::<Read>(pair.on(other, json!({}))).await;
    assert_eq!(shown.questions.len(), 1);
    let yes = pair.on(other, json!({ "questionId": question.id, "optionIds": [], "text": "Yes" }));
    pair.near.core.ask::<Answer>(yes).await;
    pair.far.core.finished(asked.id).await;
    pair.desk(|watch| watch.state == WatchState::Idle).await;

    assert_eq!(pair.act(other, json!({ "action": "rename", "title": "Ink" })).await.title, "Ink");
    assert!(pair.act(other, json!({ "action": "done" })).await.archived);
    assert!(pair.far.core.row(other).await.archived);
    assert!(!pair.act(other, json!({ "action": "unarchive" })).await.archived);
    pair.desk(|watch| watch.title == "Ink" && watch.state == WatchState::Idle).await;

    pair.lets(false).await;
    let why = pair.near.core.refused::<Read>(pair.on(other, json!({}))).await;
    assert!(why.message.contains(CLOSED), "{}", why.message);
    let watch = pair.desk(|watch| watch.unreachable.is_some()).await;
    // It hears that twice: in the answer, and from the settings of that machine, in other words.
    assert!(watch.unreachable.unwrap().ends_with("groupBots off"));
    assert!(pair.put(other, false).await.is_none());
    assert_eq!(snapshot(&pair.near.core).await.watches.len(), 0);
}

#[tokio::test]
async fn a_mochi_looks_after_the_projects_of_another_machine() {
    drives(false, false).await;
}

#[tokio::test]
async fn a_mochi_looks_after_those_of_a_machine_that_did_not_change_yet() {
    drives(false, true).await;
}

#[tokio::test]
async fn a_mochi_of_a_machine_that_did_not_change_yet_looks_after_those_here() {
    drives(true, false).await;
}

async fn starts(near: bool, far: bool) {
    let Some(mut pair) = Pair::new(near, far).await else { return };
    let asked = json!({ "threadId": pair.own, "machine": pair.far.id, "project": "project", "prompt": "Paint.",
        "requestId": "too-early" });
    let why = pair.near.core.refused::<SpawnThread>(asked).await;
    assert!(why.message.contains(CLOSED), "{}", why.message);
    pair.lets(true).await;
    let made = pair.started("/say The ink is dry.", "starts-one").await;
    let id: ThreadId = made["thread"]["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(made["address"]["coreId"], json!(pair.far.id));
    assert_eq!(pair.started("/say The ink is dry.", "starts-one").await["thread"]["id"], json!(id));
    let is_over = |watch: &Watch| watch.thread_id == id && watch.state == WatchState::Idle;
    assert_eq!(pair.desk(is_over).await.origin, Origin::Started);
    let rows = pair.far.core.ask::<threads::List>(json!({})).await.read().unwrap();
    assert_eq!(rows.len(), 2, "it is there once, beside the first one");
    let messages = pair.far.core.first_messages(id).await;
    assert_eq!(messages.last().unwrap().head.role, Role::Assistant);
}

#[tokio::test]
async fn a_mochi_starts_a_conversation_on_another_machine() {
    starts(false, false).await;
}

#[tokio::test]
async fn a_mochi_starts_one_on_a_machine_that_did_not_change_yet() {
    starts(false, true).await;
}

#[tokio::test]
async fn a_mochi_of_a_machine_that_did_not_change_yet_starts_one_here() {
    starts(true, false).await;
}

/// What ends there while its own machine is away is told once that one is back, and once.
#[tokio::test]
async fn what_ends_while_its_machine_is_away_is_told_later() {
    let mut pair = Pair::new(false, false).await.unwrap();
    pair.lets(true).await;
    pair.put(pair.other, true).await.unwrap();
    let is_followed = "SELECT count(*) FROM stewards_desk WHERE NOT touched";
    soon("the other machine knows", async || count(&pair.far.folder, is_followed) == 1).await;
    pair.near.core.crash().await;
    pair.far.core.turn(pair.other, "/say The build is broken.").await;
    assert_eq!(count(&pair.far.folder, "SELECT count(*) FROM stewards_news"), 1);
    pair.near.core = Core::start(&pair.near.folder).await;
    let facts = "SELECT count(*) FROM facts WHERE text LIKE '%The build is broken.%'";
    soon("its mochi hears of it", async || count(&pair.near.folder, facts) == 1).await;
    soon("nothing is left", async || count(&pair.far.folder, "SELECT count(*) FROM stewards_news") == 0).await;

    // It reads it in its next turn, with the machine before the id of the conversation.
    let core = pair.near.core;
    let due = "UPDATE facts SET at = 0; UPDATE timers SET at = 0 WHERE what LIKE '%Facts%'";
    pair.near.core = crate::mochis::back_later(core, &pair.near.folder, due).await;
    until(&mut pair.near.core, |snapshot| snapshot.status[0].today.wakes == 1).await;
    let told = pair.told().await;
    assert!(told.contains(&format!("/{} on ", pair.other)) && told.contains("The build is broken."), "{told}");
}

/// What a mochi only wrote to is news for later. What it follows wakes it.
#[tokio::test]
async fn a_mochi_is_not_woken_by_what_it_only_wrote_to() {
    let pair = Pair::new(false, false).await.unwrap();
    pair.lets(true).await;
    let heard = async |wakes: bool| {
        let sql = format!("SELECT count(*) FROM facts WHERE key LIKE 'remote:%:turn:%' AND wakes = {wakes}");
        soon("it is told", async || count(&pair.near.folder, &sql) == 1).await;
    };
    let note = pair.on(pair.other, json!({ "text": "The ink is dry.", "requestId": "note" }));
    pair.near.core.ask::<residents::Send>(note).await;
    heard(false).await;
    pair.put(pair.other, true).await.unwrap();
    pair.far.core.prompt(pair.other, "/say The paper is torn.").await;
    heard(true).await;
}

/// Its person has some time to answer a permission there, and its routines apart read what it follows.
#[tokio::test]
async fn a_permission_there_waits_and_a_pass_reads_there() {
    let mut pair = Pair::new(false, false).await.unwrap();
    pair.lets(true).await;
    pair.put(pair.other, true).await.unwrap();
    let read = format!("/run boite thread show {}/{}", pair.far.id, pair.other);
    let look = apart(&pair.near.core, pair.mochi, &read).await;
    let turn = pair.near.core.ask::<routines::Run>(run(&look, "one")).await.turn_id;
    let ended = pair.near.core.hear::<turns::Finished>(|ended| ended.0.id == turn).await.0;
    let said = pair.near.core.last_words(ended.thread_id).await;
    assert!(said.contains(&pair.other.to_string()) && !said.contains("expected the conversation"), "{said}");

    let began = api::Time::now().0;
    pair.far.core.prompt(pair.other, "/permit").await;
    let waits = format!("SELECT count(*) FROM facts WHERE key LIKE 'remote:%:permission:%' AND at >= {began} + 150000");
    soon("it hears of it later", async || count(&pair.near.folder, &waits) == 1).await;
}

/// A machine that is off is said to be, wherever a mochi needs it, and all goes on once it is back.
#[tokio::test]
async fn a_machine_that_is_away_is_named() {
    let mut pair = Pair::new(false, false).await.unwrap();
    pair.lets(true).await;
    pair.put(pair.other, true).await.unwrap();
    let new = json!({ "threadId": pair.own, "machine": pair.far.id, "project": "project", "prompt": "Paint.",
        "requestId": "while-away" });
    let known = pair.on(pair.other, json!({}));
    pair.far.core.crash().await;
    let why = pair.near.core.refused::<SpawnThread>(new).await.message;
    assert!(why.contains(" is unreachable (") && why.contains("the same --request-id later"), "{why}");
    let why = pair.near.core.refused::<Read>(known).await.message;
    assert!(why.contains("its events reach you once it is back"), "{why}");
    let is_away = |watch: &Watch| watch.unreachable.as_ref().is_some_and(|why| why.contains(" is unreachable"));
    until(&mut pair.near.core, |shown| shown.watches.iter().any(is_away)).await;

    pair.far.core = Core::start(&pair.far.folder).await;
    pair.desk(|watch| watch.unreachable.is_none()).await;
    pair.far.core.turn(pair.other, "/say The build is broken.").await;
    let facts = "SELECT count(*) FROM facts WHERE text LIKE '%The build is broken.%'";
    soon("its mochi hears of it", async || count(&pair.near.folder, facts) == 1).await;
}

/// Two projects of one name are told apart by their ids.
#[tokio::test]
async fn a_name_that_two_projects_have_is_none() {
    let pair = Pair::new(false, false).await.unwrap();
    let path = pair.far.folder.path().join("other").join("project");
    std::fs::create_dir_all(&path).unwrap();
    let second = pair.far.core.ask::<projects::Add>(json!({ "path": path, "name": "Project" })).await.id;
    let first = pair.far.core.row(pair.other).await.project_id.unwrap();
    // A machine names its projects when it hears of a mochi, which it does from here on.
    pair.lets(true).await;
    let new = |project: &str| {
        json!({ "threadId": pair.own, "machine": pair.far.id, "project": project, "prompt": "/say Done.",
            "requestId": project })
    };
    let why = pair.near.core.refused::<SpawnThread>(new("proJect")).await.message;
    let says = |text: &str| why.contains(text);
    assert!(says("2 projects are named") && says(first.as_str()) && says(second.as_str()), "{why}");
    let made = pair.near.core.ask::<AsItIs<SpawnThread>>(new(second.as_str())).await;
    assert_eq!(made["thread"]["projectId"], json!(second));
}

/// A project that is put away takes its conversations off what a mochi elsewhere sees, and brings them back.
#[tokio::test]
async fn a_project_that_is_put_away_is_nobodys() {
    let mut pair = Pair::new(false, false).await.unwrap();
    pair.lets(true).await;
    pair.put(pair.other, true).await.unwrap();
    let project_id = pair.far.core.row(pair.other).await.project_id.unwrap();
    let put_away = |archived: bool| json!({ "projectId": project_id, "archived": archived });
    pair.far.core.ask::<projects::Archive>(put_away(true)).await;
    soon("it is off the list", async || pair.listed().await.is_empty()).await;
    let why = pair.near.core.refused::<Read>(pair.on(pair.other, json!({}))).await;
    assert!(why.message.contains("is not a thread of the projects available to Ada"), "{}", why.message);
    pair.far.core.ask::<projects::Archive>(put_away(false)).await;
    pair.act(pair.other, json!({ "action": "unarchive" })).await;
    pair.desk(|watch| watch.state == WatchState::Idle).await;
}

/// The mochis of two machines know of each other, whatever the owner of either lets them do.
#[tokio::test]
async fn mochis_know_those_of_the_other_machines() {
    let mut pair = Pair::new(false, false).await.unwrap();
    let (_, bob) = born(&mut pair.far.core, &pair.far.folder, "Bob").await;
    let is_known = async || {
        let sql = "SELECT count(*) FROM documents WHERE id LIKE 'mochisThere/%' AND data LIKE '%Bob%'";
        count(&pair.near.folder, sql) == 1
    };
    soon("its machine heard of the other one", is_known).await;
    pair.near.core.turn(pair.own, "Who else is there?").await;
    let told = pair.told().await;
    assert!(told.contains("- Bob (") && told.contains(&bob.to_string()), "{told}");
}
