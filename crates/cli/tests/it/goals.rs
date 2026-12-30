//! What a conversation does beside its turns, and between them.

mod beside;

use crate::{
    core::{Core, Folder, script, sh, soon, words},
    restarts,
};
use api::{
    ThreadId,
    activity::{Activity, ActivityChanged, ControlActivity, SetActivity},
    asides::{AsideAnswered, AsideParams, AskAside, AskAsideParams, CancelAside, ForkAside},
    branches, code,
    messages::{Prompts, Role},
    questions,
    search::Search,
    threads::{Archive, Create, Removed, Stats, ThreadParams},
    turns::{Stop, StopParams, TurnStatus},
};
use host::Host;
use serde_json::{Value, json};
use std::{env::consts::OS, fs, path::Path};

fn aside(thread_id: ThreadId, name: &str, question: &str) -> AskAsideParams {
    AskAsideParams { thread_id, question: question.into(), request_id: format!("question-{name}") }
}

#[tokio::test]
async fn a_side_question_is_answered_while_the_agent_works() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.turn(thread.id, "the door is green").await;
    let turn = core.prompt(thread.id, "/slow 600\none two three four").await;

    core.call::<AskAside>(aside(thread.id, "one", "Which colour?\n/aside Green.")).await;
    let told = core.hear::<AsideAnswered>(|_| true).await;
    assert_eq!((told.answer.as_deref(), told.error), (Some("Green."), None));
    let fork = json!(core.call::<ForkAside>(AsideParams { thread_id: thread.id, request_id: told.request_id }).await);
    let fork = serde_json::from_value::<ThreadId>(fork["id"].clone()).unwrap();
    assert_eq!(core.finished(turn.id).await.status, TurnStatus::Done, "its agent never knew");
    assert!(core.messages(thread.id).await.iter().all(|said| !words(&said.parts).contains("Which colour?")));
    let [.., asked, answered] = &core.messages(fork).await[..] else { panic!("an empty fork") };
    assert!(words(&asked.parts).starts_with("Which colour?"));
    assert_eq!(words(&answered.parts), "Green.");
    // Its agent is told what was said, and the question.
    core.turn(fork, "and now").await;
    let known = core.last_words(fork).await;
    assert!(known.contains("the door is green") && known.contains("Which colour?"), "{known}");
    core.stop().await;
}

#[tokio::test]
async fn a_fork_from_a_side_question_has_all_that_was_said_before_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.turn(id, "one\n/tool look\ntwo\n/tool read\nthree").await;
    core.call::<AskAside>(aside(id, "one", "Which?\n/aside That one.")).await;
    let request_id = core.hear::<AsideAnswered>(|_| true).await.request_id;
    let fork = json!(core.call::<ForkAside>(AsideParams { thread_id: id, request_id }).await);
    let fork = serde_json::from_value::<ThreadId>(fork["id"].clone()).unwrap();

    let lengths = async |id| core.messages(id).await.iter().map(|said| said.parts.len()).collect::<Vec<_>>();
    let (before, after) = (lengths(id).await, lengths(fork).await);
    assert!(before[1] > 3, "{before:?}");
    assert_eq!(after, [&before[..], &[1, 1]].concat());
    core.stop().await;
}

/// Its agent has no tools, so nothing long is left for it to look up.
#[tokio::test]
async fn a_side_question_goes_with_the_whole_of_a_long_output() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    let output = "long-".repeat(4_000);
    core.turn(id, &format!("/tool /aside {output}end")).await;
    core.call::<AskAside>(aside(id, "one", "Which?")).await;
    let answer = core.hear::<AsideAnswered>(|_| true).await.answer.unwrap();
    assert!(answer.starts_with(&output) && answer.ends_with("end"), "{} bytes", answer.len());
    core.stop().await;
}

#[tokio::test]
async fn a_side_question_can_fail_or_be_cancelled() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    core.turn(thread.id, "hello").await;

    core.call::<AskAside>(aside(thread.id, "one", "What?\n/aside /slow 5000\n/aside a b c d")).await;
    let refused = core.client.call::<AskAside>(&aside(thread.id, "two", "And?")).await.unwrap_err().message;
    assert!(refused.contains("already being answered"), "{refused}");
    core.call::<CancelAside>(AsideParams { thread_id: thread.id, request_id: "question-one".into() }).await;
    let told = core.hear::<AsideAnswered>(|_| true).await;
    assert!(told.answer.is_none() && told.error.unwrap().contains("cancelled"));

    core.call::<AskAside>(aside(thread.id, "two", "What?\n/aside /fail no")).await;
    let told = core.hear::<AsideAnswered>(|_| true).await;
    assert_eq!((&*told.request_id, told.answer), ("question-two", None));
    assert!(told.error.is_some());

    let cases = [("one", "", "question", code::INVALID_PARAMS), ("a b", "What?", "requestId", code::INVALID_PARAMS)];
    for (request, question, field, code) in cases {
        let refused = core.client.call::<AskAside>(&aside(thread.id, request, question)).await.unwrap_err();
        assert_eq!((refused.code, refused.data.unwrap()["field"].take()), (code, json!(field)));
    }
    // It is work too, and ends with its conversation.
    core.call::<AskAside>(aside(thread.id, "three", "What?\n/aside /slow 60000\n/aside a b")).await;
    let pid = fs::read(folder.data().join("core.json")).unwrap();
    let pid = serde_json::from_slice::<Value>(&pid).unwrap()["pid"].clone();
    let idle = format!("/shutdown-if-idle?pid={pid}");
    assert_eq!(restarts::told(&core, "POST", &idle, "127.0.0.1", &core.token), 409);
    let wrong = AsideParams { thread_id: thread.id, request_id: "question-wrong".into() };
    core.call::<CancelAside>(wrong).await;
    core.ask::<Archive>(json!({ "threadId": thread.id })).await;
    let told = core.hear::<AsideAnswered>(|_| true).await;
    let why = told.error.unwrap();
    assert!(told.request_id == "question-three" && why.contains("cancelled"), "{why}");
    let refused = core.client.call::<AskAside>(&aside(thread.id, "one", "What?")).await.unwrap_err();
    assert_eq!((refused.code, refused.data.unwrap()["field"].take()), (code::REFUSED, json!("archived")));
    core.stop().await;
}

/// Asks how it goes, then calls a tool: the answer is the last line of a text.
const GOAL: &str = "win\n/ask how?\n/tool look";
const REACHED: &str = "[BOITE_GOAL_COMPLETE]";
const BLOCKED: &str = "[BOITE_GOAL_BLOCKED]";

impl Core {
    async fn sets(&self, thread: ThreadId, what: Value) -> Activity {
        let asked = api::merge(&json!({ "threadId": thread }).to_string(), &what.to_string());
        self.call::<SetActivity>(serde_json::from_str(&asked).unwrap()).await
    }

    async fn control(&self, thread: ThreadId, kind: &str, action: &str) -> Value {
        let asked = json!({ "threadId": thread, "kind": kind, "action": action });
        json!(self.ask::<ControlActivity>(asked).await)
    }

    /// Answers the question of the turn that runs, or of the next one.
    async fn says(&mut self, text: &str) {
        let asked = self.hear::<questions::Asked>(|_| true).await.0;
        self.reply(&asked, text).await;
    }

    /// Waits until its goal or its loop says so.
    async fn comes(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        json!(self.hear::<ActivityChanged>(|event| wanted(&json!(event.activity))).await.activity)
    }

    async fn paused(&mut self, kind: &str) -> Value {
        self.comes(|now| now[kind]["status"] == "paused").await[kind].clone()
    }
}

#[tokio::test]
async fn a_goal_goes_on_until_its_agent_says_that_it_is_reached() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.sets(id, json!({ "goal": { "objective": GOAL } })).await;
    core.says("not yet").await;
    core.says(BLOCKED).await;
    let blocked = core.paused("goal").await;
    assert_eq!((&blocked["blocked"], &blocked["iterations"]), (&json!(true), &json!(2)));
    let row = core.open(id).await;
    assert_eq!((&row["title"], &row["activityControls"]), (&json!("win"), &Value::Null));
    let said = core.messages(id).await;
    assert!(words(&said[0].parts).starts_with("/goal win\n"), "what a person types");
    assert!(words(&said[1].parts).starts_with("Work toward this goal: win\n"), "what its agent is told");

    // A command is no answer.
    core.turn(id, "/cost").await;
    assert_eq!(core.open(id).await["activity"]["goal"]["blocked"], true);
    core.prompt(id, "here it is").await;
    core.says(REACHED).await;
    let goal = core.comes(|now| now["goal"]["status"] == "complete").await["goal"].clone();
    assert_eq!((&goal["iterations"], &goal["error"]), (&json!(3), &Value::Null));
    core.stop().await;
}

#[tokio::test]
async fn a_goal_waits_for_the_person_who_stopped_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.sets(id, json!({ "goal": { "objective": GOAL } })).await;
    core.hear::<questions::Asked>(|_| true).await;
    core.call::<Stop>(StopParams { thread_id: id, expected_turn_id: None }).await;
    assert_eq!(core.paused("goal").await["error"], "Turn stopped. Resume to continue.");
    assert_eq!(core.open(id).await["activityControls"], json!({ "goal": "paused" }));

    core.control(id, "goal", "resume").await;
    core.hear::<questions::Asked>(|_| true).await;
    assert!(core.control(id, "goal", "remove").await["goal"].is_null());
    // Its turn ends with it, and none follows.
    core.hear::<api::turns::Finished>(|_| true).await;
    core.sets(id, json!({ "loop": { "prompt": "/fail no", "intervalMs": 0, "maxIterations": 5 } })).await;
    let failed = core.paused("loop").await;
    assert_eq!((&failed["error"], &failed["history"][0]["status"]), (&json!("no"), &json!("error")));
    core.control(id, "loop", "resume").await;
    let again = core.paused("loop").await;
    let turns = core.open(id).await["turns"].as_array().unwrap().len();
    assert_eq!((&again["iterations"], turns), (&json!(2), 4), "what failed is not tried again before the loop");

    core.sets(id, json!({ "loop": null, "goal": { "objective": GOAL } })).await;
    core.hear::<questions::Asked>(|_| true).await;
    let turns = core.open(id).await["turns"].as_array().unwrap().len();
    assert_eq!(turns, 5, "what failed is not tried again before the goal");
    core.ask::<Archive>(json!({ "threadId": id })).await;
    let archived = core.open(id).await;
    assert_eq!(
        (&archived["activity"]["goal"]["status"], &archived["activity"]["loop"]),
        (&json!("paused"), &Value::Null)
    );
    core.stop().await;
}

#[tokio::test]
async fn a_goal_that_a_person_completes_says_nothing_more() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    for (what, field) in [
        (json!({ "goal": { "objective": " " } }), "goal.objective"),
        (json!({ "loop": { "prompt": "", "intervalMs": 1000 } }), "loop.prompt"),
        (json!({ "loop": { "prompt": "tick", "intervalMs": 999 } }), "loop.intervalMs"),
        (json!({ "loop": { "prompt": "tick", "intervalMs": 0 } }), "loop.intervalMs"),
        (json!({ "loop": { "prompt": "tick", "intervalMs": 0, "maxIterations": 1001 } }), "loop.maxIterations"),
    ] {
        let mut asked = json!({ "threadId": id });
        asked.as_object_mut().unwrap().extend(what.as_object().unwrap().clone());
        let refused = core.refused::<SetActivity>(asked).await;
        assert_eq!((refused.code, &refused.data.unwrap()["field"]), (code::INVALID_PARAMS, &json!(field)));
    }
    assert_eq!(core.open(id).await["activityControls"], Value::Null);

    core.sets(id, json!({ "goal": { "objective": "win\n/ask really?\n/fail Too late" } })).await;
    let asked = core.hear::<questions::Asked>(|_| true).await.0;
    core.sets(id, json!({ "loop": { "prompt": "tick", "intervalMs": 0, "maxIterations": 1 } })).await;
    core.control(id, "goal", "complete").await;
    core.reply(&asked, "yes").await;
    let now = core.comes(|now| now["loop"]["status"] == "complete").await;
    assert_eq!((&now["goal"]["status"], &now["goal"]["error"]), (&json!("complete"), &Value::Null));
    let turns = core.open(id).await["turns"].as_array().unwrap().len();
    assert_eq!(turns, 2, "nobody wants the goal to be tried again before the loop");
    core.stop().await;
}

#[tokio::test]
async fn a_loop_runs_its_number_of_times_and_a_rewind_takes_them_back() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.sets(id, json!({ "loop": { "prompt": "tick", "intervalMs": 0, "maxIterations": 3 } })).await;
    let done = core.comes(|now| now["loop"]["status"] == "complete").await["loop"].clone();
    let runs = done["history"].as_array().unwrap();
    assert!(runs.iter().all(|run| run["status"] == "done" && run["summary"].as_str().unwrap().ends_with("tick")));
    assert_eq!((runs.len(), &done["iterations"]), (3, &json!(3)));
    assert_eq!(core.call::<Stats>(ThreadParams { thread_id: id }).await.prompts, 1, "a person wrote it once");
    assert_eq!(core.call::<Prompts>(ThreadParams { thread_id: id }).await.prompts.len(), 1);

    let said = core.messages(id).await;
    let second = said.iter().filter(|message| message.head.role == Role::User).nth(1).unwrap();
    assert_eq!(words(&second.parts), "/loop 3x tick");
    core.rewind(id, second.head.id).await;
    let cut = core.open(id).await["activity"]["loop"].clone();
    assert_eq!((&cut["status"], &cut["iterations"]), (&json!("paused"), &json!(1)));
    assert_eq!(cut["history"].as_array().unwrap().len(), 1);
    core.call::<branches::Unrewind>(branches::PointParams { thread_id: id, message_id: second.head.id }).await;
    assert_eq!(core.open(id).await["activity"]["loop"], done);
    core.stop().await;
}

#[tokio::test]
async fn a_goal_outlives_its_agent_and_an_accident_but_not_a_core_that_was_closed() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let id = core.thread(&folder).await.id;
    core.sets(id, json!({ "goal": { "objective": GOAL } })).await;
    core.hear::<questions::Asked>(|_| true).await;
    core.crash().await;

    let mut core = Core::start(&folder).await;
    core.subscribe(id).await;
    let goal = core.open(id).await["activity"]["goal"].clone();
    assert_eq!((&goal["status"], &goal["iterations"]), (&json!("active"), &json!(1)));
    // Its agent goes: another turn takes up this one, and the goal goes on after it.
    let (host, _) = Host::connect(&folder.data(), Path::new(env!("CARGO_BIN_EXE_boite"))).await.unwrap();
    host.stop().await;
    core.hear::<questions::Asked>(|_| true).await;
    let now = core.open(id).await;
    let goal = now["activity"]["goal"].clone();
    assert_eq!((&goal["status"], &goal["iterations"]), (&json!("active"), &json!(2)));
    assert_eq!(now["turns"][1]["execution"]["operation"], "resume");

    core.stop().await;
    let core = Core::start(&folder).await;
    let goal = core.open(id).await["activity"]["goal"].clone();
    assert_eq!((&goal["status"], &goal["error"]), (&json!("paused"), &json!("Core restarted. Resume to continue.")));
    core.stop().await;
}

/// Its host still runs for as long as an agent takes to end, and starts no other.
#[tokio::test]
async fn what_comes_due_as_the_core_closes_is_for_the_next_one() {
    let folder = Folder::new();
    folder.offers("deaf", &["one"]);
    let file = folder.data().join("providers/deaf.json");
    let mut deaf: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let boite = sh(Path::new(env!("CARGO_BIN_EXE_boite")));
    let program = script(&folder.path().join("deaf"), &format!("trap '' TERM\nexec '{boite}' \"$@\""));
    deaf["profiles"][OS]["executable"] = json!([{ "kind": "file", "value": program }]);
    fs::write(file, deaf.to_string()).unwrap();
    let mut core = Core::start(&folder).await;
    let (stays, id) = (core.thread_with(&folder, "deaf").await.id, core.thread(&folder).await.id);
    core.prompt(stays, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    core.sets(id, json!({ "loop": { "prompt": "tick", "intervalMs": 1000, "maxIterations": 2 } })).await;
    // The next round comes due while the core waits for the agent that does not listen.
    core.comes(|now| now["loop"]["iterations"] == 1 && now["loop"]["nextRunAt"].is_number()).await;
    core.stop().await;

    let mut core = Core::start(&folder).await;
    core.subscribe(id).await;
    let left = core.open(id).await;
    let (own, turns) = (&left["activity"]["loop"], left["turns"].as_array().unwrap());
    assert_eq!((&own["error"], turns.len()), (&json!("Core restarted. Resume to continue."), 1), "{turns:?}");
    core.control(id, "loop", "resume").await;
    core.comes(|now| now["loop"]["status"] == "complete").await;
    core.stop().await;
}

#[tokio::test]
async fn an_incognito_conversation_leaves_nothing() {
    let folder = Folder::new();
    let drafts = folder.path().join("drafts").to_string_lossy().into_owned();
    folder.offers("pair", &["one", "other"]);
    let mut core = Core::start_with(&folder, [("BOITE_DRAFTS_DIR", drafts.clone())]).await;
    let (root, plain) = (folder.data().join("incognito"), core.thread(&folder).await);
    let elsewhere = json!({ "projectId": plain.project_id, "providerId": "echo", "accountId": plain.account_id, "incognito": true });
    let refused = core.refused::<Create>(elsewhere).await.message;
    assert!(refused.contains("drafts project only"), "{refused}");
    let hidden = core.incognito("pair").await;
    assert!(hidden.incognito && Path::new(&hidden.cwd).starts_with(&root) && Path::new(&hidden.cwd).is_dir());

    let mut found = vec![];
    for thread in [hidden.id, plain.id] {
        core.turn(thread, "xylophone").await;
        found.push(core.ask::<Search>(json!({ "query": "xylophone" })).await);
    }
    assert!(found[0].matches.is_empty() && found[1].matches.iter().all(|found| found.thread_id == plain.id));
    // Another process finds nothing to go on with, so it is told what was said.
    core.change(hidden.id, json!({ "model": "other" })).await;
    core.turn(hidden.id, "and a cymbal").await;
    let told = core.last_words(hidden.id).await;
    assert!(told.contains("xylophone") && told.trim_end().ends_with("and a cymbal"), "{told}");
    let last = core.messages(hidden.id).await.last().unwrap().head.id;
    let fork = json!({ "threadId": hidden.id, "messageId": last });
    assert!(core.attempt::<branches::Fork>(fork).await.is_err());

    core.ask::<Archive>(json!({ "threadId": hidden.id })).await;
    let gone = core.hear::<Removed>(|_| true).await;
    assert_eq!((gone.thread_id, gone.undoable), (hidden.id, Some(false)));
    let left = |thread: ThreadId| {
        let sql =
            "SELECT (SELECT count(*) FROM messages WHERE thread = ?1) + (SELECT count(*) FROM turns WHERE thread = ?1)
                   + (SELECT count(*) FROM trash) + (SELECT count(*) FROM documents WHERE id LIKE '%/' || ?1)";
        folder.journal().query_row(sql, [thread], |row| row.get::<_, u32>(0)).unwrap()
    };
    assert_eq!(left(hidden.id), 0);

    // One that a core which ended badly had at work.
    let hidden = core.incognito("echo").await;
    core.prompt(hidden.id, "/ask forever?").await;
    core.hear::<questions::Asked>(|_| true).await;
    core.crash().await;
    assert!(Path::new(&hidden.cwd).is_dir());
    let core = Core::start_with(&folder, [("BOITE_DRAFTS_DIR", drafts)]).await;
    assert!(core.attempt::<api::threads::Get>(json!({ "threadId": hidden.id })).await.is_err());
    assert_eq!(left(hidden.id), 0);
    soon("its folder goes", async || !root.exists()).await;
    core.stop().await;
}
