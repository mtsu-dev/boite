//! What had the keyboard goes away while a person types in it, and the rest of what they type does nothing.

use crate::{Core, Window, composer::give};
use api::{projects, secrets, threads::Remove, turns};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;
use std::fs;

impl Window<'_> {
    /// Types this where the keyboard is.
    fn puts(&mut self, text: &str) {
        self.harness.event(Event::Text(text.into()));
        self.harness.step();
    }

    /// What is written in the box, unless there is none.
    fn boxed(&self) -> String {
        self.harness.query_by_role(Role::MultilineTextInput).and_then(|field| field.value()).unwrap_or_default()
    }

    /// Puts the keyboard in the field of the card, and says the first half of a value.
    fn lends(&mut self, name: &str) {
        let label = format!("Value of {name}");
        self.until(&label, |window| window.query_by_role_and_label(Role::PasswordInput, &label).is_some());
        self.harness.get_by_role(Role::PasswordInput).focus();
        self.harness.step();
        self.puts("first half");
    }
}

impl Core {
    /// Somebody says no to this card on another device.
    fn declines(&self, name: &str) {
        let cards = self.does::<secrets::Pending>(json!({}));
        let card = cards.iter().find(|card| card.name == name).unwrap();
        let answer = json!({ "threadId": card.thread_id, "requestId": card.id, "declined": true });
        self.does::<secrets::Answer>(answer);
    }
}

/// Cards of two keys at once.
fn two_cards() -> String {
    let one = "boite secret ask ONE --why the_first";
    let two = "boite secret ask TWO --why the_second";
    if cfg!(windows) { format!("/shell start /b {one} & {two}") } else { format!("/shell {one} & {two}; wait") }
}

#[test]
fn the_rest_of_a_key_whose_card_closed_lands_nowhere() {
    let Some(core) = Core::paced("late-key", 0) else { return };
    let thread = core.conversation("Needs a key", "/run boite secret ask ALONE --why to_look");
    let mut window = core.window();
    window.click("Needs a key");
    window.lends("ALONE");
    core.declines("ALONE");
    window.until("the end of the card", |window| window.query_by_role(Role::PasswordInput).is_none());
    window.harness.step();
    window.puts(" second half");
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    assert_eq!(window.boxed(), "");
    assert!(!format!("{:#?}", window.harness.root()).contains("half"), "nor was it sent");

    // With another card behind it, that one gets none of it, and has the keyboard once the person paused.
    core.rests(thread);
    window.write(&two_cards());
    window.see("Next question");
    let is_of = |window: &Harness<App>, name: &str| {
        window.query_by_role_and_label(Role::PasswordInput, &format!("Value of {name}")).is_some()
    };
    let (first, second) = if is_of(&window.harness, "ONE") { ("ONE", "TWO") } else { ("TWO", "ONE") };
    window.lends(first);
    core.declines(first);
    window.until("the other card", |window| is_of(window, second));
    window.puts(" second half");
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    assert_eq!(core.does::<secrets::Pending>(json!({})).len(), 1, "nothing was sent as the other key");
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    assert_eq!(core.does::<secrets::Pending>(json!({})).len(), 1, "nor is it in its field");
    window.puts("its own value");
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the end of the cards", |window| window.query_by_role(Role::PasswordInput).is_none());
}

#[test]
fn what_is_said_after_a_no_is_in_the_box() {
    let Some(core) = Core::paced("late-no", 0) else { return };
    core.conversation("Needs a key", "/run boite secret ask OTHER --why to_look");
    let mut window = core.window();
    window.click("Needs a key");
    window.see("to_look");
    window.click("Decline");
    window.puts("Use the one for tests");
    window.puts(", please");
    window.wait();
    assert_eq!(window.boxed(), "Use the one for tests, please");
}

#[test]
fn a_file_that_goes_while_a_person_types_sends_nothing() {
    let Some(core) = Core::paced("late-file", 0) else { return };
    fs::create_dir_all(core.folder.join("site")).unwrap();
    fs::write(core.folder.join("site/notes.txt"), "Eleven at the station.").unwrap();
    let id = core.conversation("Reads with me", "Hello");
    core.rests(id);
    let mut window = core.window();
    window.click("Reads with me");
    window.see("Hello");
    window.write("/run boite show notes.txt");
    window.until("the file", |window| window.query_by_label("File contents").is_some());
    window.harness.get_by_label("File contents").focus();
    window.harness.step();
    window.puts("Tw");
    core.does::<Remove>(json!({ "threadId": id }));
    window.until("the end of the file", |window| window.query_by_label("File contents").is_none());
    window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    window.harness.step();
    window.puts("elve");
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    assert_eq!(window.boxed(), "elve", "it is written, and stays there");
    assert!(core.threads().is_empty(), "no conversation begins with it");
    // By intent, it goes.
    window.key(Modifiers::NONE, Key::Enter);
    window.until("a conversation", |_| core.threads().len() == 1);
}

#[test]
fn a_letter_that_comes_with_a_click_elsewhere_is_written() {
    let Some(core) = Core::paced("late-click", 0) else { return };
    fs::create_dir_all(core.folder.join("site")).unwrap();
    fs::write(core.folder.join("site/notes.txt"), "at the station.").unwrap();
    let id = core.conversation("Reads with me", "Hello");
    core.rests(id);
    let mut window = core.window();
    window.click("Reads with me");
    window.see("Hello");
    window.write("/run boite show notes.txt");
    window.until("the file", |window| window.query_by_label("File contents").is_some());
    window.harness.get_by_label("File contents").focus();
    window.harness.step();
    let pos = window.harness.get_by_label("File contents").rect().left_center() - vec2(120.0, 0.0);
    let click =
        |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    window.harness.input_mut().events.extend([
        Event::Text("Z".into()),
        Event::PointerMoved(pos),
        click(true),
        click(false),
    ]);
    window.harness.step();
    let said = window.harness.get_by_label("File contents").value().unwrap_or_default();
    assert!(said.contains('Z'), "{said}");
}

#[test]
fn what_an_agent_shows_waits_behind_what_a_person_writes_in() {
    let Some(core) = Core::paced("late-shown", 0) else { return };
    fs::create_dir_all(core.folder.join("site")).unwrap();
    for name in ["mine", "theirs"] {
        fs::write(core.folder.join(format!("site/{name}.txt")), format!("The words of {name}")).unwrap();
    }
    let id = core.conversation("Shows things", "Hello");
    core.rests(id);
    let mut window = core.window();
    window.click("Shows things");
    window.see("Hello");
    let reads = |window: &mut Window, text: &str| {
        window.until(text, |window| {
            window
                .query_by_label("File contents")
                .and_then(|field| field.value())
                .is_some_and(|said| said.contains(text))
        });
    };
    window.write("/run boite show mine.txt");
    reads(&mut window, "The words of mine");
    window.harness.get_by_label("File contents").focus();
    window.harness.step();
    core.rests(id);
    let prompt = "/run boite show theirs.txt\n/allow rm -rf target";
    core.does::<turns::Start>(json!({ "threadId": id, "prompt": prompt }));
    window.see("Allow once");
    window.until("its tab", |window| window.query_by_label("theirs.txt").is_some());
    reads(&mut window, "The words of mine");
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    window.see("Allow once");
    window.hit("theirs.txt", |window| window.query_by_label("theirs.txt").map(|tab| tab.rect()));
    reads(&mut window, "The words of theirs");
}

#[test]
fn enter_says_what_its_button_does() {
    let Some(core) = Core::paced("late-enter", 0) else { return };
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    core.conversation("Cleans", "/allow rm -rf target");
    let mut window = core.window();
    window.click("Cleans");
    window.see("Allow once");
    give(&mut window, &core, "notes.md");
    window.see("Decline and send");
    window.wait();
    window.key(Modifiers::NONE, Key::Enter);
    window.see("denied");
}

#[test]
fn an_enter_that_is_held_down_or_answers_stops_no_turn() {
    let Some(core) = Core::paced("late-held", 0) else { return };
    core.conversation("A slow one", "/slow 2000\nFive words before it asks\n/choose");
    let mut window = core.window();
    window.click("A slow one");
    window.see("Stop");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("One");
    window.harness.step();
    window.key(Modifiers::SHIFT, Key::Enter);
    window.puts("two");
    assert_eq!(window.boxed(), "One\ntwo", "with Shift it begins a line");
    let waits = "Edit this waiting message: One";
    // One press, and what the keyboard repeats until it is let go.
    let holds = |window: &mut Window, pressed| {
        let (key, modifiers) = (Key::Enter, Modifiers::NONE);
        window.harness.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        window.harness.step();
    };
    holds(&mut window, true);
    window.see(waits);
    for pressed in [true, true, true, false] {
        holds(&mut window, pressed);
    }
    // It goes on to its question, which an Enter with nothing chosen leaves as it is.
    window.see("Which shape should the echo take?");
    window.key(Modifiers::NONE, Key::Enter);
    window.wait();
    window.see(waits);
    window.see("Which shape should the echo take?");
}

#[test]
fn an_incognito_conversation_is_erased_only_when_asked() {
    let Some(core) = Core::paced("late-erased", 0) else { return };
    core.conversation("The other one", "Ordinary");
    let mut window = core.window();
    window.click("Project: site");
    window.click("Drafts");
    window.see("Project: Drafts");
    window.click("Incognito");
    window.see("are erased when you leave it");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Of mine");
    window.harness.step();
    // It would go with its answer if another draft took its place.
    window.key(Modifiers::COMMAND, Key::Enter);
    window.until("the question and its answer", |window| window.query_all_by_label_contains("Of mine").count() >= 2);
    window.gone("Stop");
    let private = || core.threads().iter().any(|thread| thread.incognito);
    let archive = |window: &mut Window| {
        window.key(Modifiers::COMMAND, Key::K);
        window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
        window.harness.run_steps(2);
        window.harness.get_by_role(Role::TextInput).type_text("Archive this");
        window.harness.step();
        window.click("Archive this conversation");
        window.see("Erases this incognito conversation for good");
    };
    archive(&mut window);
    window.click("Cancel");
    window.wait();
    assert!(private());
    archive(&mut window);
    window.click("Delete");
    window.until("the end of it", |_| !private());
    window.wait();
    assert!(window.harness.query_by_label("Undo").is_none(), "there is no way back to offer");
}

#[test]
fn a_conversation_that_did_not_begin_leaves_the_next_one_alone() {
    let Some(core) = Core::paced("late-stays", 0) else { return };
    let (site, away) = (core.folder.join("site"), core.folder.join("away"));
    // No agent runs in it yet: Windows moves no folder that a program is in.
    core.does::<projects::Add>(json!({ "path": site }));
    let mut window = core.window();
    window.see("Project: site");
    fs::rename(&site, &away).unwrap();
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Too soon");
    window.harness.step();
    window.key(Modifiers::COMMAND, Key::Enter);
    window.until("the words back in the box", |window| {
        window.query_by_role(Role::MultilineTextInput).and_then(|field| field.value()).as_deref() == Some("Too soon")
    });
    fs::rename(&away, &site).unwrap();
    window.wait();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the question and its answer", |window| window.query_all_by_label_contains("Too soon").count() >= 2);
}
