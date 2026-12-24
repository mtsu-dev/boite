//! The servers that a person gave Claude Code by hand, in the file it keeps itself.

use super::PROGRAM;
use crate::{
    accounts::add,
    claude,
    core::{Core, Folder, script, sh},
    providers::describe,
    stage::Say,
};
use api::turns::TurnStatus;
use serde_json::json;
use std::{fs, path::Path};

/// Claude Code, which writes down what it starts with and leaves.
const PLAYED: &str = r#"case "$*" in *--strict-mcp-config*) ;; *stream-json*) echo "$*" >> "NOTES";; esac; exit 1"#;

/// Which file it keeps is said by a variable of the core, by one of its own, or by nobody.
#[tokio::test]
async fn they_are_in_the_file_that_this_agent_reads() {
    let folder = Folder::new();
    let other = folder.path().join("other");
    fs::create_dir_all(&other).unwrap();
    for (place, name) in [(folder.path().join("home"), "usual"), (other.clone(), "moved")] {
        fs::create_dir_all(&place).unwrap();
        let own = json!({ "mcpServers": { name: { "command": "true" } } });
        fs::write(place.join(".claude.json"), own.to_string()).unwrap();
    }
    let program = |id: &str| {
        let text = PLAYED.replace("NOTES", &sh(&folder.path().join(id)));
        json!([{ "kind": "file", "value": script(&folder.path().join(format!("{id}.sh")), &text) }])
    };
    describe(&folder, "usual", program("usual"), json!({ "protocol": "claude-sdk" }));
    let env = json!({ "CLAUDE_CONFIG_DIR": other });
    describe(&folder, "moved", program("moved"), json!({ "protocol": "claude-sdk", "env": env }));
    // Claude takes one that says nothing for one that is not there.
    let mut core = Core::start_with(&folder, [("CLAUDE_CONFIG_DIR", String::new())]).await;
    for (id, none) in [("usual", "moved"), ("moved", "usual")] {
        let thread = core.thread_with(&folder, id).await.id;
        core.turn(thread, "Hello").await;
        let args = fs::read_to_string(folder.path().join(id)).unwrap();
        assert!(args.contains(&format!("/mcp/own/{id}")) && !args.contains(&format!("own/{none}")), "{id}: {args}");
    }
    core.stop().await;
}

/// The real program: the servers of all projects are there for every account, and those of one project for the account
/// whose file has them.
#[tokio::test]
async fn claude_code_has_those_of_the_person_and_of_the_project() {
    let hello = || vec![Say::Text("Hello.")];
    let look = || vec![Say::Call("ToolSearch", json!({ "query": "+note", "max_results": 5 }))];
    let script = [hello(), look(), hello(), hello(), look(), hello()];
    let Some((folder, stage)) = claude::set(script).await else { return };
    let program = folder.path().join("notes.sh");
    fs::write(&program, PROGRAM).unwrap();
    let project = folder.path().join("project").to_string_lossy().into_owned();
    let server = |args: &[&str]| {
        let args = args.iter().map(|arg| json!(arg)).chain([json!(program)]).collect::<Vec<_>>();
        json!({ "command": "sh", "args": args, "env": { "LOG": folder.path().join("notes.log"), "KEY": "" } })
    };
    // What has a variable in it is started by Claude itself.
    let own = json!({
        "mcpServers": { "ours": server(&[]), "theirs": server(&["${NOTHING:--e}"]) },
        "projects": { project: { "mcpServers": { "here": server(&[]) }, "hasTrustDialogAccepted": true } },
    });
    fs::write(folder.path().join("home/.claude.json"), own.to_string()).unwrap();
    let env = claude::env(&folder, &stage, "").filter(|(name, _)| *name != "CLAUDE_CONFIG_DIR");
    let mut core = Core::start_with(&folder, env).await;
    core.keep_agents().await;
    let second = add(&core, "claude", true).await;
    fs::write(Path::new(&second.isolation_dir.unwrap()).join(".credentials.json"), "{}").unwrap();
    let mut found = vec![];
    for account in [None, Some(second.id)] {
        let thread = core.thread_with(&folder, "claude").await.id;
        if let Some(id) = account {
            core.change(thread, json!({ "accountId": id })).await;
        }
        for prompt in ["Hello", "Which notes are there?"] {
            let turn = core.turn(thread, prompt).await;
            assert_eq!((turn.status, turn.error), (TurnStatus::Done, None));
        }
        let heard = claude::told(stage.asked().last().unwrap());
        found.push(["ours", "theirs", "here"].map(|name| heard.contains(&format!("mcp__{name}__read_note"))));
    }
    assert_eq!(found, [[true, true, true], [true, true, false]]);
    core.stop().await;
}
