//! The real `agent-desktop` and a real program, for what a script cannot say: that the tool installs from its archive,
//! reads the desktop of the conversation and no other, and that what it writes and presses arrives.

use crate::{
    core::{Core, Folder, soon},
    internet::Internet,
};
use api::{ThreadId, desktop::Status, threads::ThreadParams};
use serde_json::Value;
use std::{env, fs, path::Path};

/// A program that asks for a name and prints it: its file, its text, what runs it, and how its windows are called.
const ASKS: [&str; 4] = if cfg!(windows) {
    let ask = "Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.Interaction]::InputBox('Name')";
    ["ask.ps1", ask, "powershell -ExecutionPolicy Bypass -File ask.ps1", "powershell"]
} else if cfg!(target_os = "macos") {
    let ask = r#"text returned of (display dialog "Name" default answer "")"#;
    ["ask.applescript", ask, "osascript ask.applescript", "osascript"]
} else {
    ["ask", "exec zenity --entry --text=Name", "sh ask", "zenity"]
};

/// What the tool says to a command of the agent.
async fn tells(core: &mut Core, thread: ThreadId, words: &str) -> Value {
    core.turn(thread, &format!("/run boite desktop {words}")).await;
    let said = core.last_words(thread).await;
    serde_json::from_str(&said).unwrap_or_else(|_| panic!("{words}: {said}"))
}

/// No window but those of the program, unless the desktop is that of the person too, as on a Mac.
async fn lists_no_other(core: &mut Core, thread: ThreadId, program: &str) {
    let all = tells(core, thread, "list-windows").await;
    let is_other = |one: &Value| !one["app_name"].as_str().is_some_and(|name| name.starts_with(program));
    let is_strange = all["data"].as_array().is_some_and(|all| all.iter().any(is_other));
    assert!(cfg!(target_os = "macos") || !is_strange, "{all}");
}

/// How the tool calls the first element that is such a one.
fn named(tree: &Value, is_it: &impl Fn(&Value) -> bool) -> Option<String> {
    let own = tree["ref_id"].as_str().filter(|_| is_it(tree)).map(String::from);
    own.or_else(|| tree["children"].as_array()?.iter().find_map(|child| named(child, is_it)))
}

/// `AGENT_DESKTOP` names the archive that npm has of it. A Mac has to let whoever runs this use Accessibility.
#[tokio::test]
#[ignore = "it needs the archive of agent-desktop, and zenity on Linux"]
async fn the_real_tool_writes_in_a_real_program() {
    let (folder, internet) = (Folder::new(), Internet::new().await);
    let archive = env::var_os("AGENT_DESKTOP").expect("AGENT_DESKTOP names the archive");
    let place = "registry.npmjs.org/agent-desktop/-/agent-desktop-1.4.1.tgz";
    internet.put(place, fs::read(archive).unwrap());
    let mut core = internet.core(&folder).await;
    let (thread, cwd) = {
        let thread = core.thread(&folder).await;
        (thread.id, thread.cwd)
    };
    let [file, ask, runs, program] = ASKS;
    fs::write(Path::new(&cwd).join(file), ask).unwrap();

    // A desktop without a window yet is not that of the person.
    core.turn(thread, "/run boite desktop start").await;
    lists_no_other(&mut core, thread, program).await;
    core.turn(thread, &format!("/run boite desktop run {runs}")).await;
    let mut asked = Value::Null;
    soon("the program asks", async || {
        lists_no_other(&mut core, thread, program).await;
        asked = tells(&mut core, thread, &format!("snapshot --app {program} -i")).await;
        asked["ok"] == true
    })
    .await;
    let tree = &asked["data"]["tree"];
    let field = named(tree, &|one| one["role"] == "textfield").expect("a field");
    let ok = named(tree, &|one| one["role"] == "button" && one["name"] == "OK").expect("a button");
    for words in [format!("set-value {field} Ada"), format!("click {ok}")] {
        let done = tells(&mut core, thread, &words).await;
        assert_eq!(done["ok"], true, "{words}: {done}");
    }
    let ran = async || core.call::<Status>(ThreadParams { thread_id: thread }).await.session.unwrap().apps.remove(0);
    soon("it has its answer", async || ran().await.exit_code.is_some()).await;
    let app = ran().await;
    assert_eq!((app.exit_code, fs::read_to_string(app.log).unwrap().trim()), (Some(0), "Ada"));
    core.stop().await;
}
