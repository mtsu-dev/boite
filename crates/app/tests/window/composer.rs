//! What a person does with the box they write in.

use super::Core;
use egui::{DroppedFile, Event, ImeEvent, Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;
use std::{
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
        window.harness.input_mut().dropped_files.push(Arc::new(Dropped(core.folder.join("site").join(name))));
        window.harness.step();
        window.see(&format!("Remove {name}"));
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
    // Once it left, the button is the one that stops the answer.
    window.until("the file with the core", |window| {
        let left = window.query_by_label("Remove large.bin").is_none();
        if !left {
            window.get_by_role_and_label(Role::Button, "Send").click();
        }
        left
    });
    window.see("large.bin");
}

/// A file as the system of a person gives it.
#[derive(Debug)]
struct Dropped(PathBuf);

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
