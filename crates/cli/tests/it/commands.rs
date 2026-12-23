//! `boite` in a terminal: the one of an agent, and the one of the owner.

use crate::core::{Core, Folder, commands, words};
use api::{
    agent::env,
    questions::{self, Asked},
    turns::Finished,
};
use serde_json::Value;
use std::process::Command;

/// What the owner reads after a command, or why it was refused. These tests may themselves run in an agent of Boite,
/// whose variables would lead to its core.
pub fn boite(folder: &Folder, words: &[&str]) -> Result<String, String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_boite"));
    for name in [env::URL, env::TOKEN, env::THREAD] {
        command.env_remove(name);
    }
    let ran = command.args(words).env("BOITE_DATA_DIR", folder.data()).current_dir(folder.path()).output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap().trim_end().to_string();
    if ran.status.success() { Ok(text(ran.stdout)) } else { Err(text(ran.stderr)) }
}

#[tokio::test]
async fn an_agent_finds_the_command_of_its_own_core() {
    let folder = Folder::new();
    let mut core = Core::start(&folder).await;
    let thread = core.thread(&folder).await;
    let lines =
        ["where", "projects", "ask Which? Red Blue", "ask list", "state inbox", "threads", "projects --data-dir x"];
    let prompt = commands(lines);
    let turn = core.prompt(thread.id, &prompt).await;
    let asked = core.hear::<Asked>(|_| true).await.0;
    core.finished(turn.id).await;

    // The question is a message of its own, and either may be the last.
    let said: String = core.messages(thread.id).await.iter().skip(1).map(|message| words(&message.parts)).collect();
    for expected in [
        &format!("thread: {}\n", thread.id),
        &format!("cwd: {}\n", thread.cwd),
        "agent: echo echo\n",
        " (this thread) no-git\n",
        &format!("asked: {}\nKeep working.", asked.id),
        &format!("question {} ({}, one option, or text): Which?\n  option ", asked.id, thread.id),
        &format!("{} needs you: question, ", thread.id),
        "no other thread is reachable; the user can turn communication on ",
    ] {
        assert!(said.contains(expected), "{expected:?} is not in:\n{said}");
    }
    assert!(!said.contains("error: "), "--data-dir changes nothing for an agent:\n{said}");

    let answer = serde_json::json!({
        "threadId": thread.id, "questionId": asked.id, "optionIds": [asked.options[0].id], "text": "as a rose",
    });
    core.ask::<questions::Answer>(answer).await;
    core.hear::<Finished>(|next| next.0.id != turn.id).await;
    assert_eq!(core.last_words(thread.id).await.trim(), "> Which?\n\nRed\nas a rose");
}

#[tokio::test]
async fn the_owner_leads_a_conversation_from_a_terminal() {
    let folder = Folder::new();
    let boite = |words: &[&str]| boite(&folder, words);
    assert!(boite(&["projects"]).unwrap_err().starts_with("error: no core has run on "));
    let mut core = Core::start(&folder).await;

    let added = boite(&["projects", "add", "project", "--name", "Mine"]).unwrap();
    assert!(added.contains("\nname: Mine\n") && added.ends_with("\ngit: no"), "{added}");
    let started = boite(&["thread", "new", "mine", "/ask ready?", "--model", "echo/echo"]).unwrap();
    let id = started.lines().next().unwrap().strip_prefix("thread: ").unwrap().to_string();
    let question = core.hear::<Asked>(|_| true).await.0;
    let busy = "error: threadId: a turn is still running; expected an idle conversation family";
    assert_eq!(boite(&["thread", "done", &id]).unwrap_err(), busy);
    let shown = boite(&["thread", "show", &id]).unwrap();
    assert!(shown.contains(&format!("\nquestion {} ({id}, ", question.id)), "{shown}");
    let answer = serde_json::json!({ "threadId": id, "questionId": question.id, "optionIds": [], "text": "yes" });
    core.ask::<questions::Answer>(answer).await;
    core.hear::<Finished>(|_| true).await;

    let title = boite(&["thread", "title", &id, "A", "better", "name"]).unwrap();
    assert_eq!(title, format!("renamed: {id} \"A better name\""));
    let line = format!("{id} idle \"A better name\" project=\"Mine\"");
    assert_eq!(boite(&["threads", "--project", "mine"]).unwrap(), format!("{line} machine=here"));
    let read = boite(&["threads", "read", &id]).unwrap();
    let last = read.strip_prefix("user: /ask ready?\nassistant: ").unwrap();
    assert!(last.contains("yes"), "{last}");
    assert!(boite(&["thread", "show", &id]).unwrap().ends_with(&format!("\nlast answer: {last}")));
    assert_eq!(boite(&["thread", "done", &id]).unwrap(), format!("done: {id}"));
    assert_eq!(boite(&["threads"]).unwrap(), "threads: none");
    assert_eq!(
        boite(&["threads", "--archived"]).unwrap(),
        format!("{} machine=here", line.replace("idle", "idle,done"))
    );

    let raw: Value = serde_json::from_str(&boite(&["settings", "--json"]).unwrap()).unwrap();
    assert_eq!(boite(&["settings", "listenOnLan"]).unwrap(), format!("listenOnLan {}", raw["listenOnLan"]));
    assert!(boite(&["ask", "Which?"]).unwrap_err().contains("--thread"));
    assert!(boite(&["ask", "Which?", "--loud"]).unwrap_err().contains("unknown flag --loud"));
}
