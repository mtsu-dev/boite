//! What the session of an agent knows of Boite already: it goes on here, and is not told that again.

use super::{Before, next::all_here};
use crate::{
    acp::fakes::{heard, install},
    brain::{config, make},
    core::{Core, Folder},
};
use api::{ThreadId, brain::Configure, threads};
use serde_json::{Value, json};
use std::fs;

/// How the guide begins, and what it says of the subagents and of the brain.
const INTRO: &str = "You run in Boite";
const TEAM: &str = "Boite subagents";
const BRAIN: &str = "Shared agent brain";

/// Which of these an agent heard with a prompt that no other one is like.
fn told(folder: &Folder, prompt: &str) -> Vec<&'static str> {
    let heard = heard(folder, "fake");
    let is_it = |line: &&String| line.contains("session/prompt") && line.contains(prompt);
    let said = heard.iter().rfind(is_it).expect("it is told");
    [INTRO, TEAM, BRAIN].into_iter().filter(|part| said.contains(part)).collect()
}

/// An agent that takes up a session of its own again.
fn agent(folder: &Folder) {
    install(folder);
    fs::write(folder.path().join("bin/fake.loads"), "").unwrap();
}

impl Before {
    /// A conversation whose session was told `parts`, as `generation` of it.
    fn session(&self, number: i64, generation: i64, parts: &[&str]) -> ThreadId {
        let thread = self.thread(number, 900 - number);
        self.set(
            thread,
            "provider_id = 'fake', account_id = 'acc_00000000000000000002', session_id = 's', session_generation = 3",
        );
        self.turn(thread, number, "done", "first");
        let receipt = json!({ "hash": "of other words", "sessionGeneration": generation });
        let receipts = parts.iter().map(|part| (part.to_string(), receipt.clone())).collect::<serde_json::Map<_, _>>();
        self.keep(&format!("coordination-sent:{thread}"), &Value::Object(receipts));
        thread
    }
}

#[tokio::test]
async fn a_session_that_knew_the_guide_is_not_told_it_again() {
    let folder = Folder::new();
    agent(&folder);
    let before = Before::in_place(&folder);
    let sql = "INSERT INTO accounts VALUES ('acc_00000000000000000002', 'fake', 'Default', NULL, 'ok', NULL, 1)";
    before.db.execute(sql, []).unwrap();
    let all = ["coordination", "delegation", "panelApps"];
    let [knows, lacks, other] = [
        before.session(1, 3, &all),
        // Its person let it have subagents since.
        before.session(2, 3, &["coordination", "panelApps"]),
        before.session(3, 2, &all),
    ];
    before.left();
    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    for (thread, prompt, parts) in [
        (knows, "Task one", &[] as &[&str]),
        (lacks, "Task two", &[TEAM]),
        (other, "Task three", &[INTRO, TEAM]),
        (knows, "Task four", &[]),
        (other, "Task five", &[]),
    ] {
        core.turn(thread, prompt).await;
        assert_eq!(told(&folder, prompt), parts, "{prompt}");
    }
    core.stop().await;
}

/// The Boite of today, where it is installed, says what it told. The brain of a person can change before it is told of it
/// here: then its words are not the ones that the session knows.
#[tokio::test]
async fn a_session_of_the_boite_of_today_knows_what_it_was_told() {
    let folder = Folder::new();
    agent(&folder);
    let Some(mut core) = Core::shipped(&folder).await else { return };
    let root = make(&folder);
    core.ask::<Configure>(json!(config(&root))).await;
    let same = core.thread_with(&folder, "fake").await;
    let new = json!({ "projectId": same.project_id, "providerId": "fake", "accountId": same.account_id });
    let changed = core.ask::<threads::Create>(new).await.read().unwrap().id;
    for (thread, prompt) in [(same.id, "Task one"), (changed, "Task two")] {
        core.subscribe(thread).await;
        core.turn(thread, prompt).await;
        assert!(told(&folder, prompt).ends_with(&[BRAIN]), "{prompt}");
    }
    core.hand_over().await;

    let mut core = Core::start(&folder).await;
    all_here(&folder).await;
    core.turn(same.id, "Task three").await;
    assert_eq!(told(&folder, "Task three"), [""; 0]);
    fs::write(root.join("AGENTS.md"), "Never say please.\n").unwrap();
    core.turn(changed, "Task four").await;
    assert_eq!(told(&folder, "Task four"), [BRAIN]);
    core.stop().await;
}
