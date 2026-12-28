//! What a person reads and does beside the conversation of a mochi, of what it is and of what it sees.

use super::Core;
use api::{mochis::Get, routines, triggers};
use egui_kittest::kittest::Queryable;
use serde_json::json;

#[test]
fn a_person_reads_what_a_mochi_is_and_what_wakes_it() {
    let Some(core) = Core::paced("mochi-info", 0) else { return };
    let id = core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.click("Info");
    window.see("Since ");
    // What it does and what it is are one tab.
    assert_eq!(window.harness.query_all_by_label("Close Desk").count(), 1);
    assert!(window.harness.query_by_label("Close Info").is_none());
    window.see("No event triggers yet.");
    window.see("Nothing noted yet.");
    window.click("Add trigger");
    window.see("What should the mochi do?");
    window.click("Back to the conversation");
    let schedule = json!({ "kind": "interval", "everyMinutes": 600 });
    core.call::<routines::Save>(json!({ "value": {
        "agentId": id, "name": "The round", "prompt": "/say Fine.", "enabled": true, "schedule": schedule,
    } }));
    core.call::<triggers::Save>(json!({ "value": {
        "agentId": id, "name": "The bell", "prompt": "/say Heard.", "enabled": true, "cooldownSeconds": 60,
        "source": { "kind": "webhook" },
    } }));
    window.see("The round");
    window.see("Webhook");
    window.click("Enable or disable The bell");
    window.until("the bell to be still", |_| !core.call::<Get>(json!({})).triggers[0].own.enabled);
    window.gone("Test The bell");
    window.click("Enable or disable The bell");
    window.see("Test The bell");
    window.click("Edit The bell");
    window.see("Back to the conversation");
}

#[test]
fn the_screen_of_a_mochi_says_that_none_is_open() {
    let Some(core) = Core::paced("mochi-screen", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.click("Screen");
    window.until("what its screen says", |window| {
        // A machine without a browser says that.
        window.query_by_label("No screen open").is_some()
            || window.query_by_label_contains("No agent browser on").is_some()
    });
    assert!(window.harness.query_by_label_contains("Open a page in this conversation's browser").is_none());
}

#[test]
fn a_person_goes_back_to_the_list_from_the_name_of_a_mochi() {
    let Some(core) = Core::paced("mochi-crumb", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Actions of Olive");
    window.gone("Back to the mochi list");
    window.click("Toggle the sidebar");
    window.click("Back to the mochi list");
    // It was read meanwhile.
    window.see("Olive, Next");
    window.gone("Back to the mochi list");
}
