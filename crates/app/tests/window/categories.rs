//! The projects of the list, in the categories a person makes.

use super::Core;
use api::{Empty, projects};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;
use std::fs;

#[test]
fn a_person_puts_a_project_in_a_category() {
    let started = Core::among("categories", 15, |folder| {
        let kept = r#"{ "display": { "own_order": true }, "experiments": ["categories"] }"#;
        fs::create_dir(folder.join("data")).unwrap();
        fs::write(folder.join("data/window.json"), kept).unwrap();
        Vec::new()
    });
    let Some(core) = started else { return };
    core.conversation("Rewrite the parser", "The first words");
    let mut window = core.window();
    window.see("Rewrite the parser");
    window.hover("site");
    window.click("Actions of site");
    window.click("Category");
    window.click("New category");
    window.until("the field of its name", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.get_by_role(Role::TextInput).type_text("Work");
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    // It takes the project, whose conversations leave the list while it is closed.
    window.click("Work");
    window.gone("Rewrite the parser");
    window.click("Work");
    window.see("Rewrite the parser");
    let kept = core.runtime.block_on(core.client.call::<projects::List>(&Empty {})).unwrap();
    assert!(kept[0].category.is_some());
}
