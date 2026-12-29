//! What a person reads beside the conversation of a mochi of what it has in hand.

use super::{Core, Window};
use api::{accounts, mochis::Save};
use egui_kittest::kittest::Queryable;
use serde_json::json;

/// How many things say this.
fn count(window: &Window, text: &str) -> usize {
    window.harness.query_all_by_label_contains(text).count()
}

#[test]
fn a_mochi_at_work_says_its_step_and_opens_on_its_last_calls() {
    let Some(core) = Core::paced("mochi-busy", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Close Desk");
    window.write("/tool one\n/tool two\n/tool three\n/tool four\n/tool five\n/pause 600000");
    window.see("5 steps so far");
    window.until("the head of what it does", |window| window.query_by_label("Now").is_some());
    // The conversation tells its calls too, and folds the first ones once more have come.
    window.wait();
    let before = ["echo one", "echo two", "echo five"].map(|call| count(&window, call));
    window.click("5 steps so far");
    window.until("its last calls", |window| {
        window.query_all_by_label_contains("echo five").count() > before[2]
            && window.query_all_by_label_contains("echo two").count() > before[1]
    });
    assert_eq!(count(&window, "echo one"), before[0], "only the last four show");
    window.click("5 steps so far");
    window.until("them folded", |window| window.query_all_by_label_contains("echo five").count() == before[2]);
}

#[test]
fn a_mochi_says_beside_its_conversation_that_it_failed_or_sleeps() {
    let Some(core) = Core::paced("mochi-hurt", 0) else { return };
    core.mochi("Olive", None);
    let accounts = core.call::<accounts::List>(json!({}));
    let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap().id;
    let runs = json!({ "providerId": "echo", "accountId": account, "permissionMode": "default" });
    core.call::<Save>(json!({ "value": { "name": "Basil", "selection": runs, "status": "paused" } }));
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Close Desk");
    window.gone("Now");
    window.write("/fail The oven is cold.");
    window.until("the head of why", |window| window.query_by_label("Now").is_some());
    window.press("Basil");
    window.see("No routine or event wakes it. Your messages still run.");
}
