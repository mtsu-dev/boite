//! Subagents: a conversation that gives work to others, and what it can do to them.

use crate::core::{Core, Folder, commands, git, repository, words};
use api::{
    Empty, ThreadId,
    agent::SpawnThread,
    messages::Prompts,
    permissions::Requested,
    providers::{self, SetEnabledParams},
    questions::Asked,
    team::{self, Child, FolderState, Settlement},
    threads::{self, Thread, ThreadParams},
    turns::{self, Finished, TurnStatus},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// A child that was given `task`, whose events this client hears.
pub async fn spawn(core: &Core, parent: ThreadId, task: &str) -> ThreadId {
    spawn_with(core, parent, task, json!({})).await
}

pub async fn spawn_with(core: &Core, parent: ThreadId, task: &str, more: Value) -> ThreadId {
    let mut params = json!({ "threadId": parent, "task": task, "requestId": task });
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let child = core.ask::<team::Spawn>(params).await.thread.read().unwrap().id;
    core.subscribe(child).await;
    child
}

/// A core that finds no agent but `echo`: a test never asks the ones of this machine for their models.
pub async fn alone(folder: &Folder) -> Core {
    let core = Core::start(folder).await;
    only_echo(&core).await;
    core
}

pub async fn only_echo(core: &Core) {
    for provider in core.call::<providers::List>(Empty {}).await.loaded {
        let provider_id = provider.read().unwrap().id;
        if provider_id != "echo" {
            core.call::<providers::SetEnabled>(SetEnabledParams { provider_id, enabled: false }).await;
        }
    }
}

async fn wait(core: &Core, parent: ThreadId) -> (Settlement, Vec<Child>) {
    let waited = core.ask::<team::Wait>(json!({ "threadId": parent, "timeoutMs": 60_000 })).await;
    assert!(!waited.timed_out);
    (waited.state, waited.agents)
}

#[tokio::test]
async fn a_child_asks_its_parent_and_says_what_it_found() {
    let folder = Folder::new();
    let core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/ask Which colour?").await;
    let (state, agents) = wait(&core, parent).await;
    assert_eq!(state, Settlement::NeedsInput);
    let line = agents[0].needs_input[0].line(child);
    assert_eq!(line, format!("  asks (blocked): \"Which colour?\"; answer: boite send {child} \"<answer>\""));
    let row = core.open(parent).await;
    assert_eq!(row["subagentQuestions"], json!([{ "threadId": child, "title": "/ask Which colour?" }]));

    let words = json!({ "threadId": parent, "toThreadId": child, "text": "blue", "requestId": "1" });
    let letter = core.ask::<team::Send>(words.clone()).await;
    assert!(letter.answered.is_some());
    assert_eq!(json!(core.ask::<team::Send>(words).await), json!(letter), "the same request is one letter");
    let (state, agents) = wait(&core, parent).await;
    assert_eq!(state, Settlement::Settled);
    let result = agents[0].result.as_ref().unwrap();
    assert_eq!(result.trim_end(), "blue", "what it says after the answer");
    assert_eq!(core.open(parent).await["subagentQuestions"], json!([]));
    let mut page = json!({ "threadId": parent, "agentId": child, "turnId": agents[0].result_ref.unwrap().turn_id });
    let end = core.ask::<team::ReadResult>(page.clone()).await.text.trim_end().chars().count();
    (page["offset"], page["limit"]) = (json!(end - 3), json!(2));
    let page = core.ask::<team::ReadResult>(page).await;
    assert_eq!((page.text.as_str(), page.next_offset), ("lu", Some(end - 1)));

    // A child gives no work, and the same request gives none twice.
    let task =
        |thread: ThreadId, task: &str| json!({ "threadId": thread, "task": task, "requestId": "/ask Which colour?" });
    assert!(core.refused::<team::Spawn>(task(child, "more")).await.message.contains("one level"));
    assert!(core.refused::<team::Spawn>(task(parent, "other")).await.message.contains("already used"));
    let same = core.ask::<team::Spawn>(task(parent, "/ask Which colour?")).await;
    assert_eq!(same.thread.read().unwrap().id, child);
    let unknown = json!({ "threadId": parent, "task": "x", "requestId": "2", "model": "nothing like it" });
    let why = core.refused::<team::Spawn>(unknown).await.message;
    assert_eq!(why, "model: no installed model matches \"nothing like it\"; run boite delegate models");
}

#[tokio::test]
async fn children_run_on_what_the_owner_allows() {
    let folder = Folder::new();
    folder.offers("pair", &["one"]);
    let core = alone(&folder).await;
    let parent = core.thread(&folder).await;
    let models = core.ask::<team::ListModels>(json!({ "threadId": parent.id })).await;
    assert_eq!(models.choices.iter().map(|it| &*it.model).collect::<Vec<_>>(), ["echo"]);
    let route =
        |model: &str| json!({ "providerId": "echo", "accountId": parent.account_id, "model": model, "effort": null });
    let mut profile = route("echo");
    (profile["id"], profile["name"]) = ("big".into(), "Big".into());
    let config = |any: bool| {
        let config = json!({ "enabled": true, "paused": false, "profiles": [profile], "anyModel": any });
        json!({ "threadId": parent.id, "config": config })
    };
    core.ask::<team::Configure>(config(true)).await;
    let task = |by: &str, name: &str| json!({ "threadId": parent.id, "task": "x", "requestId": name, by: name });
    for (by, name, profile) in
        [("title", "x", "conversation"), ("profileId", "big", "big"), ("model", "ech", "echo/echo")]
    {
        let child = core.ask::<team::Spawn>(task(by, name)).await;
        let ran = child.thread.read().unwrap().model;
        assert_eq!((&*child.profile_id, ran.as_deref()), (profile, Some("echo")), "{by}");
    }
    core.ask::<team::Configure>(config(false)).await;
    // To name what the conversation runs on is no other choice.
    let same = json!({ "threadId": parent.id, "task": "x", "requestId": "same", "model": "echo/echo" });
    core.ask::<team::Spawn>(same).await;
    let limited = json!({ "enabled": true, "paused": false, "profiles": [], "anyModel": false });
    core.ask::<team::Configure>(json!({ "threadId": parent.id, "config": limited })).await;
    core.call::<providers::SetEnabled>(SetEnabledParams { provider_id: "pair".into(), enabled: true }).await;
    core.thread_with(&folder, "pair").await;
    let why = core.refused::<team::Spawn>(task("model", "pair/one")).await.message;
    assert!(
        why.starts_with("the owner limited subagents to this conversation's model and the profiles (conversation)"),
        "{why}"
    );
}

/// Its agent stopped listing it. To name it is to choose it again, which nobody can.
#[tokio::test]
async fn a_model_that_is_gone_goes_on_in_what_a_conversation_starts() {
    let folder = Folder::new();
    folder.offers("pair", &["former", "latter"]);
    let core = Core::start(&folder).await;
    let parent = core.thread_with(&folder, "pair").await;
    core.change(parent.id, json!({ "model": "former", "effort": "high", "speed": "fast" })).await;
    let listed = |name: &str, effort: Option<&str>| {
        let profile = json!({ "id": "own", "name": name, "providerId": "pair", "accountId": parent.account_id,
            "model": "former", "effort": effort });
        let config = json!({ "enabled": true, "paused": false, "profiles": [profile], "anyModel": true });
        json!({ "threadId": parent.id, "config": config })
    };
    core.ask::<team::Configure>(listed("Own", Some("high"))).await;
    core.stop().await;
    folder.offers("pair", &["latter"]);
    let core = Core::start(&folder).await;
    let child = json!({ "threadId": parent.id, "task": "x", "requestId": "child" });
    let other = json!({ "threadId": parent.id, "project": parent.project_id, "prompt": "x", "requestId": "other" });
    let made =
        [core.ask::<team::Spawn>(child.clone()).await.thread, core.ask::<SpawnThread>(other.clone()).await.thread];
    // A child has another speed only when it is asked for.
    for (thread, speed) in made.iter().zip([None, Some("fast")]) {
        let Thread { model, effort, speed: own, .. } = thread.read().unwrap();
        assert_eq!((model.as_deref(), effort.as_deref(), own.as_deref()), (Some("former"), Some("high"), speed));
    }
    let named = |mut asked: Value| {
        (asked["model"], asked["requestId"]) = ("pair/former".into(), "named".into());
        asked
    };
    let refusals = [
        core.refused::<team::Spawn>(named(child)).await.message,
        core.refused::<SpawnThread>(named(other)).await.message,
    ];
    for why in refusals {
        assert!(why.starts_with("model: no installed model matches \"pair/former\""), "{why}");
    }
    core.ask::<team::Configure>(listed("Another name", Some("high"))).await;
    core.ask::<team::Configure>(listed("Another name", None)).await;
    let why = core.refused::<team::Configure>(listed("Another name", Some("high"))).await.message;
    assert_eq!(why, "pair has no model former.");
}

#[tokio::test]
async fn work_that_a_child_leaves_running_puts_its_result_off() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/leave 1500 all is built").await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    let team = core.ask::<team::Get>(json!({ "threadId": parent })).await;
    assert_eq!(team.settlement, Settlement::WaitingForChildren);
    assert_eq!(team.messages[0].checkpoint, Some(true));
    let (state, agents) = wait(&core, parent).await;
    assert_eq!(state, Settlement::Settled);
    assert_eq!(agents[0].result.as_deref(), Some("all is built"));
    let team = core.ask::<team::Get>(json!({ "threadId": parent })).await;
    let letters: Vec<_> = team.messages.iter().map(|letter| letter.checkpoint).collect();
    assert_eq!(letters, [Some(true), None]);
}

#[tokio::test]
async fn a_question_that_its_child_does_not_wait_for_keeps_nobody() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let parent = core.thread(&folder).await.id;
    spawn(&core, parent, "/run boite ask Blue?\n/pause 500\nGreen.").await;
    core.hear::<Asked>(|event| event.0.text == "Blue?").await;
    let (state, agents) = wait(&core, parent).await;
    assert_eq!(state, Settlement::Settled);
    assert!(agents[0].result.as_ref().is_some_and(|said| said.ends_with("Green.")));
}

/// An answer in the middle of a turn begins a new message, and only the last one is sent.
#[tokio::test]
async fn a_result_can_be_read_from_its_first_word() {
    let folder = Folder::new();
    let core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let rest = "and so do the walls ".repeat(300);
    let task = format!("The roof leaks.\n/ask Which walls?\n{rest}");
    let child = spawn_with(&core, parent, &task, json!({ "requestId": "1" })).await;
    assert_eq!(wait(&core, parent).await.0, Settlement::NeedsInput);
    let words = json!({ "threadId": parent, "toThreadId": child, "text": "All of them.", "requestId": "2" });
    core.ask::<team::Send>(words).await;
    let sent = wait(&core, parent).await.1.remove(0);
    let turn = sent.result_ref.unwrap().turn_id;
    let read = async |offset: usize| {
        let asked = json!({ "threadId": parent, "agentId": child, "turnId": turn, "offset": offset });
        core.ask::<team::ReadResult>(asked).await.text
    };
    let (start, note) = sent.result.as_deref().unwrap().split_once("\n[Cut at character ").unwrap();
    let whole = read(0).await;
    assert!(whole.contains("The roof leaks.") && !start.contains("The roof leaks."), "{whole}");
    let at = note.split_once(' ').unwrap().0.parse().unwrap();
    assert!(whole.ends_with(&format!("{start}{}", read(at).await)), "{note}");
}

#[tokio::test]
async fn whoever_stops_a_parent_pauses_its_team() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/allow rest\nall is done").await;
    core.hear::<Requested>(|_| true).await;
    let stopped = core.ask::<turns::Stop>(json!({ "threadId": parent })).await;
    assert!(stopped.stopped);
    let turn = core.hear::<Finished>(|event| event.0.thread_id == child).await.0;
    assert_eq!(turn.status, TurnStatus::Stopped);
    let team = core.ask::<team::Get>(json!({ "threadId": parent })).await;
    assert_eq!((team.config.paused, json!(team.config.paused_by)), (true, json!("stop")));
    assert!(team.messages.is_empty(), "whoever stopped it knows");
    let more = json!({ "threadId": parent, "task": "x", "requestId": "2" });
    let why = core.refused::<team::Spawn>(more).await.message;
    assert_eq!(why, "subagents are paused; boite delegate resume continues them");
    let steer = json!({ "threadId": parent, "toThreadId": child, "text": "Paint it red.", "requestId": "3" });
    assert_eq!(core.refused::<team::Send>(steer).await.message, why, "nobody reads it now");

    let resumed = core.ask::<team::ResumeTeam>(json!({ "threadId": parent })).await;
    assert_eq!((resumed.unpaused, resumed.agents), (true, vec![child]));
    // It heard its task before, so it is only told to go on.
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    let said = core.last_words(child).await;
    assert!(said.starts_with("Continue your task") && !said.contains("all is done"), "{said}");
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;

    // Somebody has to lift a pause: one that stops nothing is none.
    let stopped = core.ask::<team::StopTeam>(json!({ "threadId": parent })).await.stopped;
    let team = core.ask::<team::Get>(json!({ "threadId": parent })).await;
    assert_eq!((stopped, team.config.paused), (0, false));

    // Those put away with their parent say nothing more to it.
    let last = spawn(&core, parent, "/ask really?").await;
    core.hear::<Asked>(|_| true).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let before = core.messages(parent).await.len();
    core.ask::<threads::Archive>(json!({ "threadId": parent })).await;
    core.hear::<Finished>(|event| event.0.thread_id == last).await;
    let all = core.ask::<threads::List>(json!({ "includeArchived": false })).await;
    assert_eq!(all.text(), "[]");
    core.ask::<threads::Archive>(json!({ "threadId": parent, "archived": false })).await;
    assert_eq!(core.messages(parent).await.len(), before);
}

#[tokio::test]
async fn whoever_puts_a_child_away_knows_that_it_stopped() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    let child = spawn(&core, parent, "/pause 60000").await;
    core.ask::<threads::Archive>(json!({ "threadId": child })).await;
    let ended = core.hear::<Finished>(|event| event.0.thread_id == child).await.0;
    assert_eq!(ended.status, TurnStatus::Stopped);
    spawn(&core, parent, "all is done").await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let told = core.messages(parent).await.iter().map(|message| words(&message.parts)).collect::<String>();
    assert!(told.contains("all is done") && !told.contains("stopped"), "{told}");
}

#[tokio::test]
async fn a_child_has_a_worktree_for_as_long_as_there_is_something_in_it() {
    let folder = Folder::new();
    let path = repository(&folder);
    let names = ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"];
    let mut core = Core::start_with(&folder, names.map(|name| (name, "ada@example.com".to_string()))).await;
    let parent = core.thread(&folder).await.id;
    let own = json!({ "worktree": true });
    let child = spawn_with(&core, parent, "/run git commit --allow-empty -q -m kept", own.clone()).await;
    let (_, agents) = wait(&core, parent).await;
    let kept = agents[0].worktree.clone().unwrap();
    assert_eq!((kept.state, kept.commits), (FolderState::Kept, Some(1)), "what a wait says is final");
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    assert_eq!(kept.base, Some(git(&path, &["rev-parse", "HEAD"])));
    assert_eq!(git(Path::new(&kept.path), &["log", "-1", "--format=%s"]), "kept");
    let letter = &core.ask::<team::Get>(json!({ "threadId": parent })).await.messages[0].text;
    assert!(letter.ends_with(&kept.line()), "{letter}");

    // What git was told to leave out is work too.
    fs::write(path.join(".git/info/exclude"), "notes.txt\n").unwrap();
    let writer = spawn_with(&core, parent, "/shell echo mind the tests > notes.txt", own.clone()).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let (_, agents) = wait(&core, parent).await;
    let kept = agents.into_iter().find(|child| child.thread.read().unwrap().id == writer).unwrap().worktree.unwrap();
    assert_eq!((kept.state, kept.commits, kept.dirty), (FolderState::Kept, Some(0), Some(true)));
    assert!(Path::new(&kept.path).join("notes.txt").exists());

    // Its agent is there for a moment after its turn, and Windows moves no folder that a program runs in.
    let idle = spawn_with(&core, parent, "/linger 1000\nnothing to do", own).await;
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let removed = |agents: Vec<Child>| agents.into_iter().nth(2).unwrap().worktree.unwrap();
    let gone = removed(wait(&core, parent).await.1);
    assert_eq!(gone.state, FolderState::Removed);
    assert!(!Path::new(&gone.path).exists());

    // It is there again for what comes next.
    let more = json!({ "threadId": parent, "toThreadId": idle, "text": "go on", "requestId": "1" });
    core.ask::<team::Send>(more).await;
    let row = core.hear::<threads::Updated>(|event| {
        let row: Thread = event.0.read().unwrap();
        row.id == idle && row.worktree_removed.is_none()
    });
    assert_eq!(row.await.0.read().unwrap().cwd, gone.path);
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    assert_ne!(child, idle);
}

/// Nobody writes to a parent how a team ended that somebody stopped: only its wait hears that the worktrees were seen.
#[tokio::test]
async fn a_wait_ends_with_a_team_that_somebody_stops() {
    let folder = Folder::new();
    repository(&folder);
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    spawn_with(&core, parent, "/slow 60000\nfar away", json!({ "worktree": true })).await;
    core.writes().await;
    let waits = core.ask::<team::Wait>(json!({ "threadId": parent, "timeoutMs": 20_000 }));
    let (waited, _) = tokio::join!(waits, core.ask::<team::StopTeam>(json!({ "threadId": parent })));
    assert_eq!((waited.timed_out, waited.state), (false, Settlement::Settled));
}

#[tokio::test]
async fn an_agent_leads_its_team_from_a_terminal() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let parent = core.thread(&folder).await.id;
    // The letters of its child wait for the end of its turn.
    let alone = |lines: &[&str]| format!("/alone\n{}", commands(lines));
    let lines = ["delegate spawn /ask now? --title Helper --context light", "delegate wait", "delegate list"];
    let said = core.answer(parent, &alone(&lines)).await;
    let child = core.ask::<team::Get>(json!({ "threadId": parent })).await.agents[0].thread.read().unwrap().id;
    assert!(core.call::<Prompts>(ThreadParams { thread_id: child }).await.prompts.is_empty(), "its work is no prompt");
    for expected in [
        &format!("agent: {child}\nmodel: echo/echo context=light (this conversation)\nstatus: "),
        "\nIts result comes back to you as a message. Keep working or end your turn; do not poll.\nstate: needs_input\n",
        &format!("  asks (blocked): \"now?\"; answer: boite send {child} \"<answer>\"\n"),
        "subagents: on; 1 running, 0 waiting, 0 done, 0 failed, 0 stopped\n",
        " echo/echo context=light \"Helper\"\n",
        "\nResults arrive as messages: keep working or end your turn, do not poll.\n",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }

    let lines = [
        &format!("send {child} yes"),
        &format!("delegate wait {child}"),
        "delegate list",
        "delegate stop",
        "delegate spawn more",
        "delegate resume",
        "delegate models",
        "delegate profiles",
        "delegate wait x",
        "delegate spawn conversation as before",
    ];
    // The question of its child, which it is told of once it is done.
    core.hear::<Finished>(|event| event.0.thread_id == parent).await;
    let said = core.answer(parent, &alone(&lines)).await;
    for expected in [
        "\nIt goes on with that answer.\nstate: result_available\ntimed out: no\n",
        "subagents: on; 0 running, 0 waiting, 1 done, 0 failed, 0 stopped\n",
        &format!("\n  result: boite delegate result {child} trn_"),
        "stopped: 0\nsubagents: paused by its agent (boite delegate resume)\n",
        "error: subagents are paused; boite delegate resume continues them\n",
        "The team is no longer paused.\nNo stopped subagent to continue.\n",
        "\nany model: yes, see boite delegate models\nwithout --model or --profile: this conversation's model\n",
        " (this conversation)\nstatus: ",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
}
