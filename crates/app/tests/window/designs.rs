//! What a person said of places in a design goes with a message: seen over its text, taken out one by one, and still
//! there once it is sent. `tests/page.rs` opens the canvas where they say it.

use super::Core;
use api::composer::Put;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, Queryable};
use serde_json::json;
use std::fs;

#[test]
fn the_pins_of_a_design_go_with_a_message() {
    let started = Core::among("design-pins", 0, |folder| {
        fs::create_dir(folder.join("data")).unwrap();
        fs::write(folder.join("data/window.json"), r#"{ "experiments": ["design"] }"#).unwrap();
        Vec::new()
    });
    let Some(core) = started else { return };
    let thread = core.conversation("Change the shop", "Here");
    core.rests(thread);
    let pin = |id: &str, text: &str| {
        let bounds = json!({ "x": 10, "y": 20, "width": 0, "height": 0 });
        let place = json!({ "slug": "shop", "frameId": "phone", "frameTitle": "Phone", "pinId": id, "author": "user" });
        json!({ "id": id, "url": "about:srcdoc", "selector": "main > h1", "text": text, "bounds": bounds, "design": place })
    };
    let pins = [pin("one", "Larger, please"), pin("two", "In red")];
    let input = json!({ "text": "", "attachments": [], "queued": [], "paused": false, "previewReferences": pins });
    let written = json!({ "section": "inputs", "id": thread, "expectedRevision": 0, "value": { "input": input } });
    assert!(core.does::<Put>(written).accepted);

    let mut window = core.window();
    window.click("Change the shop");
    window.see("#1 Larger, please");
    window.see("#2 In red");
    window.click("Remove pin #1");
    window.gone("#1 Larger, please");
    window.see("#1 In red");
    // They are a message without a word of it.
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    let told = || By::new().role(Role::Label).label_contains("main > h1");
    window.until("what the agent was told", |window| window.query_all(told()).count() == 1);
    window.gone("Remove pin #1");
    window.see("#1 In red");

    // Only where pages are drawn is there a canvas.
    if app::web::draws() {
        window.click("#1 In red");
        window.until("the canvas", |window| window.query_by_role_and_label(Role::Button, "Close Design").is_some());
    } else {
        assert!(window.harness.query_by_role_and_label(Role::Button, "#1 In red").is_none(), "it leads nowhere");
    }
}
