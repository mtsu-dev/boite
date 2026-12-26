//! What a person does with the box they write in.

use super::{Core, Window};
use egui::{DroppedFile, Event, ImeEvent, Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{self, Queryable};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[test]
fn a_person_changes_what_waits_and_what_was_written_stays() {
    let Some(core) = Core::start("queue") else { return };
    core.conversation("A slow one", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.click("A slow one");
    window.see("Stop");
    window.write("First of all");
    window.write("Then this");
    window.see("Edit this waiting message: First of all");
    window.click("Edit this waiting message: Then this");
    window.gone("Edit this waiting message: Then this");
    window.until("the prompt in the box", |window| {
        window.get_by_role(Role::MultilineTextInput).value().as_deref() == Some("Then this")
    });
    window.click("Delete this pending message");
    window.gone("Edit this waiting message: First of all");
    // Another window, on another device, has what this one wrote.
    window.wait();
    let mut other = core.window();
    other.click("A slow one");
    other.until("the draft", |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.is_some_and(|field| field.value().as_deref() == Some("Then this"))
    });
    // They go on from its end.
    other.harness.get_by_role(Role::MultilineTextInput).type_text(" too");
    other.harness.step();
    let written = other.harness.get_by_role(Role::MultilineTextInput).value();
    assert_eq!(written.as_deref(), Some("Then this too"));
}

#[test]
fn the_enter_of_an_input_method_does_not_send() {
    let Some(core) = Core::start("letters") else { return };
    core.conversation("In Vietnamese", "First");
    let mut window = core.window();
    window.click("In Vietnamese");
    window.see("First");
    window.gone("Stop");
    let preedit = |text: &str| Event::Ime(ImeEvent::Preedit { text: text.into(), active_range_chars: None });
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.harness.event(preedit("d"));
    window.harness.step();
    // The Enter that chooses the letters, as systems that pass it on say it.
    window.harness.input_mut().events.extend([key(Key::Enter), Event::Ime(ImeEvent::Commit("đi".into()))]);
    window.harness.step();
    window.wait();
    let written = window.harness.get_by_role(Role::MultilineTextInput).value();
    assert_eq!(written.as_deref(), Some("đi"), "it is chosen, and still in the box");
    window.harness.key_press(Key::Enter);
    window.until("the answer", |window| window.query_all_by_label_contains("đi").count() > 1);
}

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

#[test]
fn a_person_sends_files_and_a_command() {
    let Some(core) = Core::start("files") else { return };
    core.conversation("With files", "Ready");
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    fs::write(core.folder.join("site/large.bin"), vec![7_u8; 6 << 20]).unwrap();
    let mut window = core.window();
    window.click("With files");
    window.see("Ready");
    for name in ["notes.md", "large.bin"] {
        give(&mut window, &core, name);
    }
    window.click("Remove notes.md");
    window.gone("Remove notes.md");
    // A command is chosen from what its first letters can be, then the file goes with it.
    window.harness.get_by_role(Role::MultilineTextInput).type_text("/sh");
    window.harness.step();
    window.see("/shout");
    window.harness.key_press(Key::Enter);
    window.harness.step();
    let written = window.harness.get_by_role(Role::MultilineTextInput).value();
    assert_eq!(written.as_deref(), Some("/shout "));
    send_with(&mut window, "large.bin");
    window.see("large.bin");
}

/// Drops a file of the project on the window.
pub fn give(window: &mut Window, core: &Core, name: &str) {
    window.harness.input_mut().dropped_files.push(Arc::new(Dropped(core.folder.join("site").join(name))));
    window.harness.step();
    window.see(&format!("Remove {name}"));
}

/// Sends what is written with this file, once the core has it.
fn send_with(window: &mut Window, name: &str) {
    let clicked = Cell::new(false);
    window.until("the file with the core", |window| {
        let held = window.query_by_label(&format!("Remove {name}")).is_some();
        // The frame that takes a click still shows the file. One more click could fall on "Stop", at the same place.
        clicked.set(held && !clicked.get());
        if clicked.get() {
            window.get_by_role_and_label(Role::Button, "Send").click();
        }
        !held
    });
}

#[test]
fn a_message_that_cannot_be_sent_again_comes_back_with_its_file() {
    let Some(core) = Core::start("resent") else { return };
    let thread = core.conversation("With a file", "Ready");
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    let mut window = core.window();
    window.click("With a file");
    window.see("Ready");
    window.gone("Stop");
    give(&mut window, &core, "notes.md");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Read them");
    window.harness.step();
    send_with(&mut window, "notes.md");
    let said = || kittest::By::new().role(Role::Label).label_contains("Read them");
    window.until("the question and its answer", |window| window.query_all(said()).count() == 2);
    window.gone("Stop");
    // Its agent has no account any more, so the core takes the message back and sends nothing.
    core.forget_account(thread);
    window.click("Retry this answer");
    window.until("the words in the box", |window| {
        window.get_by_role(Role::MultilineTextInput).value().as_deref() == Some("Read them")
    });
    window.see("Remove notes.md");
}

/// A file as the system of a person gives it.
#[derive(Debug)]
pub struct Dropped(pub PathBuf);

impl DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|error| error.to_string())
    }
}

#[test]
fn a_person_chooses_a_model_its_effort_and_what_is_allowed() {
    let Some(core) = Core::start("choices") else { return };
    core.conversation("A choice", "Hello");
    let mut window = core.window();
    window.click("A choice");
    // The box of a new conversation has the same controls elsewhere.
    window.see("Hello");
    window.click("Model: Echo");
    window.click("Low");
    window.see("Effort: Low");
    window.harness.key_press(Key::Escape);
    window.harness.step();
    window.click("Effort: Low");
    window.harness.key_press(Key::End);
    window.see("Effort: High");
    window.harness.key_press(Key::ArrowLeft);
    window.see("Effort: Low");
    window.harness.key_press(Key::Escape);
    window.harness.step();
    window.click("Permission: Ask first");
    window.see("Edit freely");
    window.harness.get_by_role_and_label(Role::RadioButton, "Edit freely").click();
    window.see("Permission: Edit freely");
    // Another window has the same: the core knows it.
    window.wait();
    let mut other = core.window();
    other.click("A choice");
    other.see("Effort: Low");
    other.see("Permission: Edit freely");
}
