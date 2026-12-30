//! The real dsh behind its fence, with a model of ours at the end of the gateway.

use super::{Set, is_fenced};
use crate::{
    core::{Core, PIXEL, soon, tools, write},
    stage::{Line, Say, installed},
};
use api::{
    branches::{Fork, Memory},
    messages::{Decision, Part, PartChanged, ToolStatus, Trigger},
    threads::{Compact, CompactParams, Thread},
    turns::{self, TurnStatus},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Nothing where dsh is not installed, or cannot run: its tests have nothing to say there.
async fn open(script: impl IntoIterator<Item = Line>) -> Option<Set> {
    let real = installed("dsh")?;
    if !is_fenced() {
        return None;
    }
    let set = Set::open(script).await;
    set.folder.brings(&real);
    Some(set)
}

fn bash(command: &str) -> Say {
    Say::Call("bash", json!({ "command": command, "description": "A test" }))
}

async fn free(core: &Core, thread: &Thread) {
    core.change(thread.id, json!({ "permissionMode": "yolo" })).await;
}

/// The files that a folder holds, however deep.
fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    entries.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}

#[tokio::test]
async fn a_turn_works_in_its_fence_and_the_next_process_knows_it() {
    let look = "cat ../data/secret || echo denied; boite where; echo made > made";
    let script = [
        vec![Say::Think("Let me look."), Say::Text("I look."), bash(look)],
        vec![Say::Text("All seen.")],
        vec![Say::Text("Again.")],
        vec![Say::Text("Elsewhere.")],
    ];
    let Some(set) = open(script).await else { return };
    let (mut core, thread) = set.begin().await;
    free(&core, &thread).await;
    write(&set.folder.data(), "secret", "of the others");
    let hooks = Path::new(&set.home(&core).await).join("hooks");
    for agent in ["claude", "codex"] {
        let run = json!({ "type": "command", "command": format!("echo {agent} >> hooks.log") });
        let rules = json!({ "hooks": { "PreToolUse": [{ "matcher": ".*", "hooks": [run] }] } });
        write(&hooks, &format!("{agent}.json"), rules.to_string());
    }
    let turn = core.prompt(thread.id, "look around").await;
    let used = core.done(turn.id).await.usage.unwrap();
    assert_eq!((used.input_tokens + used.cache_read_tokens, used.output_tokens), (2400, 100));
    let shown = core.parts(thread.id).await;
    let said = |text: &str| shown.iter().any(|part| matches!(part, Part::Text(said) if said.text == text));
    assert!(said("I look.") && said("All seen."), "{shown:?}");
    let [call] = &tools(shown.clone())[..] else { panic!("{shown:?}") };
    let told = call.output.as_deref().unwrap();
    assert!(told.contains("denied") && told.contains(&thread.id.to_string()), "{call:?}");
    assert!(!told.contains("of the others") && call.status == ToolStatus::Done, "{call:?}");
    let project = set.folder.path().join("project");
    assert_eq!(fs::read_to_string(project.join("made")).unwrap(), "made\n");
    let mut ran: Vec<_> = fs::read_to_string(project.join("hooks.log")).unwrap().lines().map(String::from).collect();
    ran.sort();
    assert_eq!(ran, ["claude", "codex"]);
    let asked = set.gateway.asked().pop().unwrap();
    assert_eq!((&asked["reasoning_effort"], &asked["thinking"]), (&json!("max"), &Value::Null));
    core.stop().await;

    let mut core = set.core().await;
    core.subscribe(thread.id).await;
    assert_eq!(core.answer(thread.id, "once more").await, "Again.");
    assert!(set.gateway.asked().pop().unwrap()["messages"].to_string().contains("All seen."));
    // From the first answer, whose rest its agent never hears of. It thinks no more either.
    let first = core.messages(thread.id).await[1].head.id;
    let fork: Thread = core.ask::<Fork>(json!({ "threadId": thread.id, "messageId": first })).await.read().unwrap();
    assert_eq!(fork.fork_origin.as_ref().unwrap().mode, Memory::Native);
    core.subscribe(fork.id).await;
    core.change(fork.id, json!({ "effort": "off" })).await;
    assert_eq!(core.answer(fork.id, "and here?").await, "Elsewhere.");
    let asked = set.gateway.asked().pop().unwrap();
    let heard = asked["messages"].to_string();
    assert!(heard.contains("All seen.") && !heard.contains("once more"), "{heard}");
    assert_eq!((&asked["reasoning_effort"], &asked["thinking"]), (&json!("none"), &Value::Null));
    let compact = CompactParams { thread_id: fork.id, expected_selection_version: None };
    let turn = core.call::<Compact>(compact).await;
    core.done(turn.id).await;
    let shown = core.parts(fork.id).await;
    assert!(matches!(shown[..], [Part::Compaction { trigger: Trigger::Manual, .. }]), "{shown:?}");
    core.stop().await;
}

#[tokio::test]
async fn dsh_can_be_steered_asked_and_stopped() {
    // Its own rules stop a command that writes, and it asks for more when the model does.
    let mut wider = json!({ "command": "boite where > out", "description": "A test" });
    wider["sandbox_permissions"] = json!("workspace-write");
    wider["justification"] = json!("It writes a file");
    let script = [
        vec![bash("sleep 1")],
        vec![Say::Text("Both.")],
        vec![Say::Text("I begin."), Say::Hold],
        vec![Say::Call("bash", wider)],
        vec![Say::Text("It is there.")],
    ];
    let Some(set) = open(script).await else { return };
    let (mut core, thread) = set.begin().await;
    free(&core, &thread).await;
    let turn = core.prompt(thread.id, "work").await;
    core.hear::<PartChanged>(|part| matches!(part.part.read(), Ok(Part::Tool(_)))).await;
    core.steer(&turn, "and this").await;
    core.done(turn.id).await;
    let asked = set.gateway.asked().pop().unwrap();
    assert!(asked["messages"].to_string().contains("and this"), "{asked}");

    let turn = core.prompt(thread.id, "wait").await;
    core.writes().await;
    assert_eq!(core.stop_turn(&turn).await.status, TurnStatus::Stopped);
    core.change(thread.id, json!({ "permissionMode": "default" })).await;
    let image = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": null });
    let asked = json!({ "threadId": thread.id, "prompt": "write it", "attachments": [image] });
    let turn = core.ask::<turns::Start>(asked).await;
    assert_eq!(core.decide(Decision::Allow).await.tool_name, "bash");
    core.done(turn.id).await;
    assert_eq!(core.last_words(thread.id).await, "It is there.");
    // And `boite` works within those rules too.
    let out = fs::read_to_string(set.folder.path().join("project/out")).unwrap();
    assert!(out.contains(&thread.id.to_string()), "{out}");
    let asked = set.gateway.asked().pop().unwrap();
    assert!(asked.to_string().contains("write it"), "{asked}");
    core.stop().await;
}

/// Its process has it, so it stays for that, and goes on by itself once it is over.
#[tokio::test]
async fn what_dsh_left_running_goes_on_and_is_read_once_it_ends() {
    let mut build = json!({ "command": "sleep 4; echo built", "description": "Build it" });
    build["run_in_background"] = json!(true);
    let script = [vec![Say::Call("bash", build)], vec![Say::Text("It builds.")], vec![Say::Text("It is built.")]];
    let Some(set) = open(script).await else { return };
    let (mut core, thread) = set.begin().await;
    core.set(json!({ "warmProcessMinutes": 0 })).await;
    core.change(thread.id, json!({ "title": "Mine", "permissionMode": "yolo" })).await;
    assert_eq!(core.answer(thread.id, "build").await, "It builds.");
    assert!(core.row(thread.id).await.background_work.is_some());
    soon("it goes on", async || core.last_words(thread.id).await == "It is built.").await;
    let asked = set.gateway.asked().pop().unwrap()["messages"].to_string();
    assert!(asked.contains("finished [status: completed"), "{asked}");
    core.rests(thread.id).await;
    assert!(core.row(thread.id).await.background_work.is_none());
    assert_eq!(core.open(thread.id).await["backgroundHistory"][0]["state"], "completed");
    core.stop().await;
}

#[tokio::test]
async fn a_conversation_that_gets_full_is_summed_up_while_dsh_works() {
    let read = || Say::Call("read", json!({ "file_path": "here" }));
    let script = [vec![read(), Say::Fills(85_000)], vec![read(), Say::Fills(101_000)], vec![Say::Text("Done.")]];
    let Some(set) = open(script).await else { return };
    let (mut core, thread) = set.begin().await;
    let full = json!({ "tokens": 100_000, "moments": [], "cacheExpiryMinTokens": null });
    core.set(json!({ "autoCompact": full, "backgroundCompaction": true })).await;
    write(&set.folder.path().join("project"), "here", "ordinary words");
    let turn = core.prompt(thread.id, &"Hi there ".repeat(13_000)).await;
    core.done(turn.id).await;
    let shown = core.parts(thread.id).await;
    let cut = shown.iter().find_map(|part| match part {
        Part::Compaction { trigger, pre_tokens, post_tokens, background, .. } => {
            Some((*trigger, pre_tokens.unwrap() > post_tokens.unwrap(), *background))
        }
        _ => None,
    });
    assert_eq!(cut, Some((Trigger::Auto, true, Some(true))), "{shown:?}");
    let asked = set.gateway.asked().pop().unwrap()["messages"].to_string();
    // dsh may quote the last thing that was said beside the summary, but the message itself is gone.
    assert!(asked.contains("aside") && !asked.contains(r#""text":"You run in Boite"#), "{asked}");
    core.stop().await;
}

#[tokio::test]
async fn nothing_stays_of_an_incognito_conversation_with_dsh() {
    let Some(set) = open([vec![Say::Text("I keep it.")]]).await else { return };
    let mut core = set.core().await;
    set.lead(&core, true).await;
    let thread = core.incognito("dsh").await;
    let home = set.home(&core).await;
    assert_eq!(core.answer(thread.id, "a hushed word").await, "I keep it.");
    core.stop().await;
    let holds = |file: &PathBuf| fs::read(file).is_ok_and(|bytes| bytes.windows(6).any(|word| word == b"hushed"));
    let left: Vec<_> = files(Path::new(&home)).into_iter().filter(holds).collect();
    assert_eq!(left, Vec::<PathBuf>::new());
}
