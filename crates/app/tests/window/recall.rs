//! What a person does with what they said before, and with what their agent thinks they say next.

use super::{Core, Window};
use api::composer::List;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{self, Queryable};
use serde_json::json;

const EDITS: &str = "Editing a sent message";

fn holds(window: &mut Window, text: &str) {
    window.until(&format!("{text:?} in the box"), |window| {
        window.get_by_role(Role::MultilineTextInput).value().unwrap_or_default() == text
    });
}

/// Puts the keyboard in the box of the conversation that is shown.
fn enter(window: &mut Window) {
    window.gone("Stop");
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
}

#[test]
fn the_arrows_walk_what_was_said_and_one_of_them_is_replaced() {
    let Some(core) = Core::paced("recall", 0) else { return };
    let thread = core.conversation("Walked", "First words");
    core.rests(thread);
    let mut window = core.window();
    window.click("Walked");
    window.see("First words");
    window.ask("Second words");
    window.ask("Third words");
    enter(&mut window);
    window.key(Modifiers::NONE, Key::ArrowUp);
    holds(&mut window, "Third words");
    window.see(EDITS);
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.key(Modifiers::NONE, Key::ArrowUp);
    holds(&mut window, "First words");
    window.key(Modifiers::NONE, Key::ArrowDown);
    holds(&mut window, "Second words");
    // Nothing went yet, and nothing goes when they let go of it.
    window.key(Modifiers::NONE, Key::Escape);
    holds(&mut window, "");
    window.until("the end of the edit", |window| window.query_by_label_contains(EDITS).is_none());
    window.see("Third words");
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.key(Modifiers::NONE, Key::ArrowUp);
    holds(&mut window, "Second words");
    window.write(" said better");
    let said = |text: &'static str| kittest::By::new().role(Role::Label).label_contains(text);
    window.until("the new words and their answer", |window| {
        window.query_all(said("Second words said better")).count() == 2
            && window.query_all(said("Third words")).count() == 0
    });
    holds(&mut window, "");
}

#[test]
fn one_that_waits_goes_back_where_it_was() {
    let Some(core) = Core::start("waited") else { return };
    core.conversation("A slow one", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.click("A slow one");
    window.see("Stop");
    window.write("First of all");
    window.write("Then this");
    window.see("Edit this waiting message: Then this");
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowUp);
    holds(&mut window, "Then this");
    window.see("Editing a queued message");
    window.harness.get_by_role(Role::MultilineTextInput).type_text(" or not");
    window.harness.step();
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Edit this waiting message: Then this");
    holds(&mut window, "");
    // The turn goes on, and the core has both in their order.
    window.see("Stop");
    window.wait();
    window.until("both with the core", |_| {
        let all = core.does::<List>(json!({})).read().unwrap();
        let mut queued = all.iter().filter_map(|record| Some(&record.value.as_ref()?.input.queued));
        queued.any(|queued| queued.iter().map(|one| &*one.text).eq(["First of all", "Then this"]))
    });
    let mut other = core.window();
    other.see("Edit this waiting message: First of all");
    other.see("Edit this waiting message: Then this");
}

#[test]
fn tab_takes_what_the_agent_suggests_and_escape_puts_it_away() {
    let Some(core) = Core::paced("suggested", 0) else { return };
    let thread = core.conversation("Suggests", "/suggest Run the tests\nwritten");
    core.rests(thread);
    let mut window = core.window();
    window.click("Suggests");
    enter(&mut window);
    window.see("Suggested next message: Run the tests");
    window.key(Modifiers::NONE, Key::Tab);
    holds(&mut window, "Run the tests");
    window.gone("Suggested next message: Run the tests");
    let typed = [(Modifiers::COMMAND, Key::A), (Modifiers::NONE, Key::Backspace)];
    typed.into_iter().for_each(|(with, key)| window.key(with, key));
    window.see("Suggested next message: Run the tests");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Suggested next message: Run the tests");
    let field = window.harness.get_by_role(Role::MultilineTextInput);
    assert!(field.is_focused(), "the keyboard stays in the box");
}

#[test]
fn what_was_undone_is_put_back_from_the_box() {
    let Some(core) = Core::paced("redo", 0) else { return };
    let thread = core.conversation("Undone", "Kept words");
    core.rests(thread);
    let mut window = core.window();
    window.click("Undone");
    window.see("Kept words");
    window.ask("Taken words");
    window.write("/redo ");
    window.see("Nothing to put back");
    enter(&mut window);
    for key in [Key::A, Key::Backspace] {
        window.key(if key == Key::A { Modifiers::COMMAND } else { Modifiers::NONE }, key);
    }
    window.write("/undo ");
    holds(&mut window, "Taken words");
    for key in [Key::A, Key::Backspace] {
        window.key(if key == Key::A { Modifiers::COMMAND } else { Modifiers::NONE }, key);
    }
    window.write("/redo ");
    let said = || kittest::By::new().role(Role::Label).label_contains("Taken words");
    window.until("the exchange", |window| window.query_all(said()).count() == 2);
}

#[test]
fn a_person_reads_what_became_of_the_files_of_what_they_took_back() {
    let Some(core) = Core::paced("files-back", 0) else { return };
    let thread = core.conversation("With a file", "/shell echo mine > notes.txt");
    core.rests(thread);
    let notes = core.folder.join("site").join("notes.txt");
    assert!(notes.exists());
    let mut window = core.window();
    window.click("With a file");
    window.see("echo mine > notes.txt");
    enter(&mut window);
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.see(EDITS);
    window.key(Modifiers::COMMAND, Key::A);
    window.write("Something else");
    window.see("Files restored");
    window.see("1 file the removed turns changed is back as it was.");
    assert!(!notes.exists());
    // It stays until it is put away.
    window.click("Close");
    window.gone("Files restored");
}
