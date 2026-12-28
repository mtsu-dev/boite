//! What a person is asked, once they put it aside to write something else, and what they put away by the keyboard.

use super::Core;
use api::{questions, secrets};
use app::App;
use egui::{Event, Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;

#[test]
fn a_question_is_folded_to_write_a_message() {
    let Some(core) = Core::paced("folds", 0) else { return };
    core.conversation("Asks", "/choose");
    let mut window = core.window();
    window.click("Asks");
    window.see("Skip question");
    window.click("Fold the question and write a message");
    window.gone("Skip question");
    let hint = |window: &Harness<App>| {
        let field = window.get_by_role(Role::MultilineTextInput).accesskit_node();
        field.placeholder().map(str::to_string)
    };
    window
        .until("what comes of a message", |window| hint(window).as_deref() == Some("A message waits until you answer"));
    // Neither a digit nor what is written answers it.
    window.key(Modifiers::NONE, Key::Num1);
    window.write("1 more thing");
    window.wait();
    let asked = || core.runtime.block_on(core.client.call::<questions::List>(&Default::default())).unwrap();
    assert_eq!(asked().len(), 1);
    window.see("1 more thing");
    // Read again, it still leaves the box alone.
    window.click("Open the question");
    window.see("Skip question");
    window.write("And another");
    window.wait();
    assert_eq!(asked().len(), 1);
    window.click("Answer in writing");
    window.until("the box", |window| hint(window).as_deref() == Some("Or type your own answer"));
    window.write("In the middle");
    window.until("the answer", |_| asked().is_empty());
}

#[test]
fn what_is_written_on_a_folded_card_waits_there() {
    let Some(core) = Core::paced("folds-key", 0) else { return };
    core.conversation("Needs a key", "/run boite secret ask LATER --why to_look");
    let mut window = core.window();
    window.click("Needs a key");
    let is_there = |window: &Harness<App>| window.query_by_role(Role::PasswordInput).is_some();
    window.until("the field", is_there);
    window.harness.get_by_role(Role::PasswordInput).focus();
    window.harness.step();
    window.harness.event(Event::Text("abcd".into()));
    window.harness.step();
    window.click("Fold the question");
    window.until("the end of the field", |window| !is_there(window));
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    let asked = || core.does::<secrets::Pending>(json!({})).len();
    assert_eq!(asked(), 1);
    // Nobody can read what is in it: it goes, as an empty one would not.
    window.click("Open the question");
    window.until("the field", is_there);
    window.harness.get_by_role(Role::PasswordInput).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the end of the card", |window| !is_there(window));
    assert_eq!(asked(), 0);
}

#[test]
fn escape_puts_away_the_notice_that_has_the_keyboard() {
    let Some(core) = Core::paced("folds-notice", 0) else { return };
    let thread = core.conversation("Over soon", "Hello");
    core.rests(thread);
    let mut window = core.window();
    window.hover("Over soon");
    window.click("Mark done");
    window.see("Undo");
    // From elsewhere it stays.
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Undo");
    window.harness.get_by_role_and_label(Role::Button, "Undo").focus();
    window.harness.step();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Undo");
    assert!(core.threads().iter().all(|one| one.id != thread || one.archived), "it was not taken back");
}

#[test]
fn a_key_pasted_where_no_project_is_goes_to_the_drafts() {
    let Some(core) = Core::paced("folds-paste", 0) else { return };
    let projects = || core.runtime.block_on(core.client.call::<api::projects::List>(&api::Empty {})).unwrap();
    assert!(projects().is_empty());
    let mut window = core.window();
    window.see("Incognito");
    window.click("Incognito");
    window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.harness.event(Event::Paste(format!("Use sk-{} there", "sample".repeat(6))));
    window.harness.step();
    window.click("Protect the key");
    window.gone("API key detected");
    let text = window.harness.get_by_role(Role::MultilineTextInput).value().unwrap_or_default();
    assert!(text.starts_with("Use secret:sec_paste_"), "{text}");
    assert_eq!(json!(projects()[0].kind), json!("drafts"));
}
