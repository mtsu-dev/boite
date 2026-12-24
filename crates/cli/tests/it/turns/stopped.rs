//! What a person stops: what they said in it, and the agent that worked on it.

use crate::{
    core::{Core, Folder, holds, soon},
    mochis::{born, snapshot, until},
    mochis_passes::apart,
    team::{alone, spawn},
};
use api::{
    ThreadId, devices,
    messages::Role,
    trace,
    turns::{Stop, Turn, TurnStatus},
};
use host::Host;
use serde_json::{Value, json};
use std::path::Path;

const TOLD: &str = "[Earlier interrupted user message]";

/// The process of the agent of a conversation, if it has one.
async fn agent(core: &Core, thread_id: ThreadId) -> Option<u32> {
    let known = core.call::<trace::Get>(trace::GetParams { thread_id, limit: None }).await;
    known.iter().find(|process| process.exited_at.is_none()).map(|process| process.pid)
}

/// Stops a turn, and sees its agent go with what that left running, which nobody is told is lost.
async fn goes(core: &mut Core, turn: &Turn) {
    let thread = turn.thread_id;
    assert!(core.row(thread).await.background_work.is_some() && agent(core, thread).await.is_some());
    assert_eq!(core.stop_turn(turn).await.status, TurnStatus::Stopped);
    soon("its agent is gone", async || agent(core, thread).await.is_none()).await;
    let open = core.open(thread).await;
    let left = &open["backgroundHistory"][0];
    assert_eq!((&open["backgroundWork"], &left["state"]), (&Value::Null, &json!("cancelled")));
    let told = json!(core.messages(thread).await).to_string();
    assert!(!told.contains("Background work"), "{told}");
    assert_eq!(core.answer(thread, "Go on").await, "Go on");
}

#[tokio::test]
async fn the_next_prompt_tells_again_what_was_stopped_until_one_is_answered() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "Earlier request").await;
    for more in ["Also keep the keyboard", "Use violet accents"] {
        let turn = core.prompt(thread, "/slow 60000\nfar away").await;
        core.writes().await;
        core.steer(&turn, more).await;
        core.stop_turn(&turn).await;
    }

    // It is in the journal, where another core finds it, and a command of the agent stays as it is.
    core.stop().await;
    let mut core = Core::reopen(&folder, thread).await;
    let command = core.answer(thread, "/think of nothing").await;
    assert!(!command.contains(TOLD), "{command}");
    let answer = core.answer(thread, "Go on").await;
    holds(&answer, &["Earlier user messages were interrupted", "\nCurrent user request:\nGo on"]);
    let at = |text: &str| answer.find(text).unwrap_or_else(|| panic!("{text:?} is not in:\n{answer}"));
    assert!(at("Also keep the keyboard") < at("Use violet accents") && !answer.contains("Earlier request"));
    assert_eq!(answer.matches(TOLD).count(), 2, "what was only for the test agent is none of them:\n{answer}");
    assert_eq!(core.said(thread).await.last().unwrap(), "Go on", "the page shows what was typed");
    assert_eq!(core.answer(thread, "And then").await, "And then");
    core.stop().await;
}

#[tokio::test]
async fn a_command_stays_one_for_an_agent_that_had_no_session_yet() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "Earlier request").await;
    core.stop().await;
    // As after a first message that was stopped before its agent said what the session is called.
    let without = "UPDATE threads SET data = json_remove(data, '$.sessionId', '$.sessionResumeAt')";
    assert_eq!(folder.journal().execute(without, []).unwrap(), 1);
    let mut core = Core::reopen(&folder, thread).await;
    assert_eq!(core.answer(thread, "/status").await, "/status");
    core.stop().await;
}

#[tokio::test]
async fn files_of_a_stopped_message_go_with_the_next_one() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "Earlier request").await;
    let file = |name: &str| json!({ "kind": "file", "mimeType": "text/plain", "data": "YnJpZWY=", "name": name });
    let turn = core.prompt(thread, "/slow 60000\nfar away").await;
    core.writes().await;
    let more = json!({ "threadId": thread, "turnId": turn.id, "prompt": "Read this", "clientRequestId": "more",
        "attachments": [file("brief.txt")] });
    assert!(core.ask::<api::turns::Steer>(more).await.accepted);
    core.stop_turn(&turn).await;
    let answer = core.answer(thread, "Go on").await;
    let path = answer.split("[File: brief.txt, at ").nth(1).and_then(|rest| rest.split(']').next()).unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "brief");
    core.stop().await;
}

/// However long it would have been kept for the next prompt.
#[tokio::test]
async fn an_agent_that_is_stopped_goes_with_all_it_left_running() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    core.keep_agents().await;
    let thread = core.thread(&folder).await.id;
    core.turn(thread, "hello").await;
    let before = agent(&core, thread).await;
    let turn = core.prompt(thread, "/leave 60000 the build\n/ask go on?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    assert_eq!(agent(&core, thread).await, before, "it was kept for that one");
    goes(&mut core, &turn).await;

    // One that hears nothing any more is ended where it is.
    core.turn(thread, "/leave 60000 the build").await;
    let turn = core.prompt(thread, "/ask more?").await;
    goes(&mut core, &turn).await;
    core.stop().await;
}

/// What waits behind a turn is for another agent once that is stopped, and nothing else starts one.
#[tokio::test]
async fn an_agent_on_a_screen_goes_as_well_and_another_has_what_waits() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let shown = devices::FocusParams { thread_id: Some(thread), attentive: true, ..devices::FocusParams::default() };
    core.call::<devices::Focus>(shown).await;
    core.turn(thread, "hello").await;
    let before = agent(&core, thread).await;
    assert!(before.is_some(), "it stays while somebody looks");
    let turn = core.prompt(thread, "/ask go on?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    core.queue_up(thread, "And then?").await;
    core.stop_turn(&turn).await;
    core.next_end(thread).await;
    let after = agent(&core, thread).await;
    assert!(after.is_some() && after != before && core.last_words(thread).await == "And then?");

    let turn = core.prompt(thread, "/ask go on?").await;
    core.hear::<api::questions::Asked>(|_| true).await;
    core.stop_turn(&turn).await;
    soon("its agent is gone", async || agent(&core, thread).await.is_none()).await;
    core.stop().await;
}

/// All that an agent has said and done in a turn.
async fn written(core: &Core, turn: &Turn) -> String {
    let messages = core.messages(turn.thread_id).await;
    let its = messages.iter().filter(|said| said.head.turn_id == turn.id && said.head.role == Role::Assistant);
    its.map(|said| json!(said.parts).to_string()).collect()
}

/// The host of a core that is gone ends, and its agents with it.
async fn host_ends(folder: &Folder) {
    let (host, _) = Host::connect(&folder.data(), Path::new(env!("CARGO_BIN_EXE_boite"))).await.unwrap();
    host.stop().await;
}

/// What an agent writes, and what its call prints, is with the host alone until the next thing it does. The host ends
/// too when a person closes Boite, or the machine shuts down.
#[tokio::test]
async fn what_was_being_written_is_there_once_boite_opens_again() {
    const TEXT: &str = "Paint the fence, and then the gate behind it";
    for is_closed in [true, false] {
        let folder = Folder::new();
        let core = Core::start(&folder).await;
        let mut turns = vec![];
        for (prompt, last) in [(format!("/call\n{TEXT}\n/pause 60000"), TEXT), ("/build 60000".into(), "crate-1 ")] {
            let thread = core.thread(&folder).await.id;
            let turn = core.prompt(thread, &prompt).await;
            soon("it is seen", async || written(&core, &turn).await.contains(last)).await;
            turns.push((turn, last));
        }
        if is_closed {
            core.stop().await;
        } else {
            core.hand_over().await;
            host_ends(&folder).await;
        }
        let core = Core::start(&folder).await;
        for (turn, last) in turns {
            let after = written(&core, &turn).await;
            assert!(after.contains(last), "closed: {is_closed}, {after}");
        }
        core.stop().await;
    }
}

#[tokio::test]
async fn what_an_agent_said_under_the_next_core_is_not_taken_back() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let words = (0..60).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, &format!("/slow 40\n{words}\n/call\n/pause 60000")).await;
    soon("it writes", async || written(&core, &turn).await.contains("w5 ")).await;
    core.hand_over().await;
    let core = Core::start(&folder).await;
    soon("it has gone on", async || written(&core, &turn).await.contains(r#""type":"tool""#)).await;
    core.crash().await;
    host_ends(&folder).await;
    let core = Core::start(&folder).await;
    let after = written(&core, &turn).await;
    assert!(after.contains(&words), "{after}");
    core.stop().await;
}

/// Power that fails tells nobody.
#[tokio::test]
async fn a_long_answer_does_not_go_with_the_machine() {
    let folder = Folder::new();
    let core = Core::start(&folder).await;
    let words = (0..60).map(|word| format!("w{word}")).collect::<Vec<_>>().join(" ");
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, &format!("/slow 60\n{words}\n/pause 60000")).await;
    soon("it writes", async || written(&core, &turn).await.contains("w55 ")).await;
    core.crash().await;
    host_ends(&folder).await;
    let core = Core::start(&folder).await;
    let after = written(&core, &turn).await;
    assert!(after.contains("w9 "), "{after}");
    core.stop().await;
}

/// Whoever looks at a turn that has just ended may still press stop.
#[tokio::test]
async fn a_stop_that_comes_too_late_stops_nothing_else() {
    let folder = Folder::new();
    let mut core = alone(&folder).await;
    let (id, own) = born(&mut core, &folder, "Pixel").await;
    let ended = core.turn(own, "/say Here.").await;
    spawn(&core, own, "/pause 60000").await;
    let look = apart(&core, id, "/pause 60000").await;
    core.runs(&look).await;
    let late = json!({ "threadId": own, "expectedTurnId": ended.id });
    assert!(!core.ask::<Stop>(late).await.stopped);
    assert_eq!(snapshot(&core).await.status[0].passes.len(), 1);
    // Its subagent still worked too.
    assert!(core.ask::<Stop>(json!({ "threadId": own })).await.stopped);
    until(&mut core, |shown| shown.status[0].passes.is_empty()).await;
    core.stop().await;
}
