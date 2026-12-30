//! What a person pointed at in a page goes with the words that name it, and only its name is seen. `tests/page.rs` has
//! somebody point at it.

use super::{Core, STUCK, Window};
use api::composer::{List, Put, Record};
use egui::{Key, Modifiers, accesskit::Role, vec2};
use egui_kittest::kittest::{By, Queryable};
use serde_json::{Value, json};
use std::time::Instant;

const EDITS: &str = "Editing a sent message";

fn holds(window: &mut Window, text: &str) {
    window.until(&format!("{text:?} in the box"), |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.is_some_and(|field| field.value().unwrap_or_default() == text)
    });
}

/// The words in the conversation, and those of the agent, which says what it was told.
fn is_answered(window: &mut Window, text: &str) {
    window.until("the words alone", |window| window.query_all_by_role_and_label(Role::Label, text).count() > 0);
    let told = || By::new().role(Role::Label).label_contains("#buy-button");
    window.until("what the agent was told", |window| window.query_all(told()).count() == 1);
    window.gone("Stop");
}

impl Core {
    /// What the box with this text names, once the core has it.
    fn refers(&self, window: &mut Window, text: &str) -> Value {
        let start = Instant::now();
        loop {
            window.wait();
            let records = self.does::<List>(json!({})).read().unwrap();
            let input = |record: &Record| record.value.as_ref().map(|value| value.input.clone());
            if let Some(input) = records.iter().filter_map(input).find(|input| input.text == text) {
                return input.more.get("previewReferences").cloned().unwrap_or_default();
            }
            assert!(start.elapsed() < STUCK, "the core never had {text:?}");
        }
    }
}

#[test]
fn what_a_person_pointed_at_goes_with_its_name() {
    let Some(core) = Core::paced("points", 0) else { return };
    let thread = core.conversation("Change the shop", "Here");
    core.rests(thread);
    let bounds = json!({ "x": 10, "y": 20.5, "width": 80, "height": 24 });
    let one = json!({ "id": "one", "url": "https://bikes.example/shop", "selector": "#buy-button", "text": "Buy now",
        "bounds": bounds, "mention": { "start": 5, "end": 13 } });
    let input = json!({ "text": "Make @Buy now bigger", "attachments": [], "queued": [], "paused": false,
        "previewReferences": [one] });
    let written = json!({ "section": "inputs", "id": thread, "expectedRevision": 0, "value": { "input": input } });
    assert!(core.does::<Put>(written).accepted);

    let mut window = core.window();
    // As high as the words and the whole answer: it follows its end, and what is out of view is not in the page.
    window.harness.set_size(vec2(1280.0, 1400.0));
    window.click("Change the shop");
    holds(&mut window, "Make @Buy now bigger");
    window.harness.get_by_role(Role::MultilineTextInput).type_text(" please");
    window.harness.step();
    let names = core.refers(&mut window, "Make @Buy now bigger please");
    assert_eq!(names[0]["mention"], json!({ "start": 5, "end": 13 }));
    window.key(Modifiers::NONE, Key::Enter);
    is_answered(&mut window, "Make @Buy now bigger please");

    // It is still named by the prompt that takes the place of this one.
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowUp);
    holds(&mut window, "Make @Buy now bigger please");
    window.see(EDITS);
    window.write(" and red");
    is_answered(&mut window, "Make @Buy now bigger please and red");

    // Without its name, it stays here.
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Make @Buy no");
    window.harness.step();
    assert!(core.refers(&mut window, "Make @Buy no").is_null());
}

/// The keys that go on elsewhere sent it all the same.
#[test]
fn a_goal_that_names_something_of_a_page_goes_with_no_key() {
    for modifiers in [Modifiers::NONE, Modifiers::COMMAND] {
        // One core each: the next window of the same one may open the conversation by itself.
        let Some(core) = Core::paced("points-goal", 0) else { return };
        let thread = core.conversation("Change the shop", "Here");
        core.rests(thread);
        let bounds = json!({ "x": 10, "y": 20.5, "width": 80, "height": 24 });
        let one = json!({ "id": "one", "url": "https://bikes.example/shop", "selector": "#buy-button",
            "text": "Buy now", "bounds": bounds, "mention": { "start": 6, "end": 14 } });
        let input = json!({ "text": "/goal @Buy now bigger", "attachments": [], "queued": [], "paused": false,
            "previewReferences": [one] });
        let written = json!({ "section": "inputs", "id": thread, "expectedRevision": 0, "value": { "input": input } });
        assert!(core.does::<Put>(written).accepted);
        let mut window = core.window();
        window.click("Change the shop");
        holds(&mut window, "/goal @Buy now bigger");
        window.harness.get_by_role(Role::MultilineTextInput).focus();
        window.harness.step();
        window.key(modifiers, Key::Enter);
        window.see(
            "Element references cannot be used with /goal or /loop. Send a regular message or remove the references.",
        );
        holds(&mut window, "/goal @Buy now bigger");
    }
}
