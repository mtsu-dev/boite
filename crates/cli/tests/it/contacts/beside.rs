//! What is near the logins of an agent, and is none.

use super::{
    NEAR, Person,
    closed::{has_walls, neighbours},
};
use crate::{
    core::{Folder, write},
    mcp::Agent,
    providers::describe,
};
use serde_json::json;
use std::env::consts::OS;

/// The programs of a machine have one folder together, with a folder for each in it. An agent keeps its login in its
/// own: a project in that of another program is as good as any.
#[tokio::test]
async fn a_project_beside_the_login_of_an_agent_is_worked_in() {
    if !has_walls() {
        return;
    }
    let folder = Folder::new();
    let profile = json!({
        "executable": [{ "kind": "file", "value": env!("CARGO_BIN_EXE_boite") }],
        "isolation": { "XDG_DATA_HOME": "{isolationDir}" },
    });
    let keeper = json!({
        "roots": ["{home}/.local/share/keeper", "{isolationDir}"],
        "auth": { "kind": "oauth-cli", "session": ["keeper/auth.json"] },
        "profiles": { OS: profile },
    });
    describe(&folder, "keeper", json!([]), keeper);
    write(folder.path(), "keeper/auth.json", "{}");
    // All of the test is in there, its project too.
    let env = vec![("XDG_DATA_HOME", folder.path().to_string_lossy().into_owned())];
    let (mut ada, bob, ..) = neighbours(Person::within(folder, "Ada", NEAR, env).await).await;
    ada.thread = ada.core().thread_with(&ada.person.folder, "keeper").await.id;
    bob.send(&ada, "Which blue is it?").await;
    ada.hears("Which blue is it?").await;
    ada.core().rests(ada.thread).await;
    let agent = Agent::new(&mut ada.person.core, ada.thread).await;
    let said = ada.runs(&agent, "cat src/main.rs").await.unwrap();
    assert!(said.contains(r"one\ntwo\n"), "{said}");
}
