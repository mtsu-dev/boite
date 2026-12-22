//! A job of BoiteOS that an agent started ends: its conversation hears of it, once, as `docs/internals/job-wakes.md`
//! says. The words are checked one by one, for another program reads them.

use crate::{
    core::{Core, Folder},
    team::{answer, spawn},
    workspace::{ask, refused},
};
use api::{
    ThreadId, code,
    messages::{Part, Role},
    questions::Asked,
    talk, team,
    threads::{self, ThreadParams},
    turns::{Finished, Operation, Stop, Turn},
    wakes::{JobWake, Outcome},
};
use serde_json::json;
use std::{
    io::Write,
    process::{Command, Stdio},
};

const ONE: &str = "A BoiteOS job this thread started ended; BoiteOS has marked it read. Act on its result, or end your \
    turn if you already have it.\n\nJob ";
const PAUSED: &str = "the thread is paused";

async fn wake(core: &Core, thread: ThreadId, job: &str, text: &str) -> Outcome {
    ask::<JobWake>(core, json!({ "threadId": thread, "job": job, "text": text })).await
}

fn ignored(reason: &str) -> Outcome {
    Outcome::Ignored { reason: reason.into() }
}

/// The next turn that ends in a conversation, what its agent read first, and what a person sees in its place.
async fn next(core: &mut Core, thread: ThreadId) -> (Turn, String, String) {
    let turn = core.hear::<Finished>(|event| event.0.thread_id == thread).await.0;
    let messages = core.messages(thread).await;
    let opening = messages.iter().find(|it| it.head.turn_id == turn.id && it.head.role != Role::Assistant).unwrap();
    let Part::Text(said) = opening.parts[0].read().unwrap() else { panic!("no words") };
    (turn, said.text, said.more.get("displayText").and_then(|shown| shown.as_str()).unwrap_or_default().into())
}

#[tokio::test]
async fn a_job_wakes_the_conversation_that_started_it_once() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let Outcome::Started { turn_id } = wake(&core, thread, "j123", "build finished: exit 0\n").await else {
        panic!("it was free");
    };
    let (turn, said, shown) = next(&mut core, thread).await;
    assert_eq!((turn.id, turn.execution.operation), (turn_id, Some(Operation::Background)));
    assert_eq!((said, &*shown), (format!("{ONE}j123:\nbuild finished: exit 0"), "Job ended"));
    assert_eq!(wake(&core, thread, "j123", "build finished: exit 0").await, Outcome::Duplicate);

    // It is cut on a letter, and says so.
    wake(&core, thread, "j124", &"é".repeat(5000)).await;
    let (_, said, _) = next(&mut core, thread).await;
    assert_eq!(said, format!("{ONE}j124:\n{}\n[cut: 1808 more bytes]", "é".repeat(4096)));

    let nobody = json!({ "threadId": "thr_nope", "job": "j1", "text": "done" });
    assert_eq!(ask::<JobWake>(&core, nobody).await, ignored("unknown or deleted thread"));
    assert_eq!(wake(&core, thread, "j1", " \n").await, ignored("empty text"));
    let wrong = refused::<JobWake>(&core, json!({ "threadId": thread, "job": "bad id", "text": "done" })).await;
    assert_eq!(wrong.code, code::INVALID_PARAMS);

    // A child is told where its answer goes.
    let child = spawn(&core, thread, "a task").await;
    core.hear::<Finished>(|event| event.0.thread_id == child).await;
    wake(&core, child, "j1", "done").await;
    let (_, said, _) = next(&mut core, child).await;
    assert!(said.ends_with("goes to your parent's conversation, as your answers to its tasks do."), "{said}");
    assert!(
        json!(ask::<team::Get>(&core, json!({ "threadId": thread })).await.messages).to_string().contains("a task")
    );

    ask::<threads::Archive>(&core, json!({ "threadId": thread })).await;
    assert_eq!(wake(&core, thread, "j2", "done").await, ignored("archived thread"));
    core.stop().await;
}

#[tokio::test]
async fn jobs_that_end_during_a_turn_are_told_together_after_it() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let turn = core.prompt(thread, "/ask ready?").await.id;
    let question = core.hear::<Asked>(|_| true).await.0;
    assert_eq!(wake(&core, thread, "j1", "tests passed").await, Outcome::Queued);
    assert_eq!(wake(&core, thread, "j2", "build failed: exit 2").await, Outcome::Queued);
    let team = ask::<team::Get>(&core, json!({ "threadId": thread })).await;
    assert!(team.messages.is_empty(), "no agent wrote them");
    core.crash().await;

    let mut core = Core::start(&folder).await;
    core.call::<threads::Subscribe>(ThreadParams { thread_id: thread }).await;
    assert_eq!(wake(&core, thread, "j1", "tests passed").await, Outcome::Duplicate);
    answer(&core, &question, "yes").await;
    core.finished(turn).await;
    let (turn, said, shown) = next(&mut core, thread).await;
    assert_eq!((turn.execution.operation, &*shown), (Some(Operation::Background), "Job ended"));
    let expected = "2 BoiteOS jobs this thread started ended; BoiteOS has marked them read. Act on their results, or \
        end your turn if you already have them.\n\nJob j1:\ntests passed\n\nJob j2:\nbuild failed: exit 2";
    assert_eq!(said, expected);
    core.stop().await;
}

#[tokio::test]
async fn a_person_who_stops_or_pauses_it_is_not_woken_again() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let set = |paused: bool, mode: &str| {
        let config = json!({ "mode": mode, "resources": "", "remote": false, "paused": paused });
        json!({ "threadId": thread, "config": config })
    };
    for (round, mode) in ["team", "off"].into_iter().enumerate() {
        ask::<talk::Configure>(&core, set(false, mode)).await;
        let turn = core.prompt(thread, "/ask ready?").await.id;
        core.hear::<Asked>(|_| true).await;
        assert_eq!(wake(&core, thread, &format!("kept{round}"), "done").await, Outcome::Queued);
        assert!(ask::<Stop>(&core, json!({ "threadId": thread })).await.stopped);
        core.finished(turn).await;
        assert_eq!(wake(&core, thread, &format!("new{round}"), "done").await, ignored(PAUSED));

        // Whoever writes again hears of the next one, and of none before it.
        let turn = core.prompt(thread, "go on").await.id;
        core.finished(turn).await;
        wake(&core, thread, &format!("next{round}"), "done").await;
        assert_eq!(next(&mut core, thread).await.1, format!("{ONE}next{round}:\ndone"));
    }

    ask::<talk::Configure>(&core, set(true, "team")).await;
    assert_eq!(wake(&core, thread, "j1", "done").await, ignored(PAUSED));
    ask::<talk::Configure>(&core, set(false, "team")).await;
    wake(&core, thread, "j1", "done").await;
    assert_eq!(next(&mut core, thread).await.1, format!("{ONE}j1:\ndone"));
    core.stop().await;
}

/// What BoiteOS runs: the code it ends with, and all it wrote.
fn job_wake(folder: &Folder, words: &[&str], text: &str, env: &[(&str, &str)]) -> (Option<i32>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
    for name in [api::agent::env::URL, api::agent::env::TOKEN, api::agent::env::THREAD] {
        command.env_remove(name);
    }
    command.args(["threads", "job-wake"]).args(words).env("BOITE_DATA_DIR", folder.data()).envs(env.iter().copied());
    let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut running = pipes.spawn().unwrap();
    // One that refuses at once reads nothing.
    let _ = running.stdin.take().unwrap().write_all(text.as_bytes());
    let ran = running.wait_with_output().unwrap();
    (ran.status.code(), String::from_utf8([ran.stdout, ran.stderr].concat()).unwrap())
}

#[tokio::test]
async fn boite_os_reads_one_line() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await.id;
    let id = thread.to_string();
    let run = |words: &[&str], text: &str, env: &[(&str, &str)]| job_wake(&folder, words, text, env);
    // The wake script may still have the variable of the job.
    let own = [(api::agent::env::THREAD, &*id)];
    assert_eq!(run(&[&id, "j42"], "lint clean", &own), (Some(0), "job-wake: started\n".into()));
    assert_eq!(next(&mut core, thread).await.1, format!("{ONE}j42:\nlint clean"));
    assert_eq!(run(&[&id, "j42"], "lint clean", &[]), (Some(0), "job-wake: duplicate\n".into()));
    let gone = run(&["thr_missing", "j43"], "lint clean", &[]);
    assert_eq!(gone, (Some(0), "job-wake: ignored: unknown or deleted thread\n".into()));
    assert_eq!(run(&[&id, "j44"], "", &[]), (Some(0), "job-wake: ignored: empty text\n".into()));
    let (code, said) = run(&[&id, "j42", "--json"], "lint clean", &[]);
    assert_eq!((code, &*said), (Some(0), "{\"outcome\":\"duplicate\"}\n"));

    for name in [api::agent::env::URL, api::agent::env::TOKEN] {
        let (code, said) = run(&[&id, "j45"], "x", &[(name, "something")]);
        assert!(code == Some(1) && said.contains("owner-only outside the agent environment"), "{said}");
    }
    core.stop().await;
    assert_eq!(run(&[&id, "j46"], "x", &[]).0, Some(1), "BoiteOS tries again");
}
