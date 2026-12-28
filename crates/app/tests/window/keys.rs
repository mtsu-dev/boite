//! The keys, wherever the person is: each does there what it does in the web interface.

use super::{Core, Window};
use api::mochis;
use app::App;
use egui::{Event, Key, Modifiers, Shape, accesskit::Role, epaint::ClippedShape};
use egui_kittest::{
    Harness, Node,
    kittest::{NodeT, Queryable},
};
use serde_json::json;
use std::fs;

const BOTH: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

impl Window<'_> {
    /// Writes where the keyboard is, without looking for the field.
    fn taps(&mut self, text: &str) {
        self.harness.event(Event::Text(text.into()));
        self.harness.step();
    }

    /// What the one-line field holds, when there is one.
    fn in_field(&self) -> Option<String> {
        let field = self.harness.query_by_role(Role::TextInput)?;
        Some(field.value().unwrap_or_default())
    }

    fn finds_a_project(&mut self) {
        self.key(Modifiers::COMMAND, Key::F);
        self.until("the projects", |window| window.query_by_role(Role::TextInput).is_some());
        self.harness.run_steps(2);
    }

    /// How often this is on screen, as it is drawn.
    pub(super) fn is_drawn(&self, text: &str) -> usize {
        let is_it = |one: &&ClippedShape| matches!(&one.shape, Shape::Text(one) if one.galley.text() == text);
        self.harness.output().shapes.iter().filter(is_it).count()
    }

    /// Waits until one of these words is in view, and the other out of it.
    #[track_caller]
    fn has_in_view(&mut self, seen: &str, away: &str) {
        let draws = |window: &Harness<App>, words: &str| {
            let is_it =
                |one: &ClippedShape| matches!(&one.shape, Shape::Text(one) if one.galley.text().contains(words));
            window.output().shapes.iter().any(is_it)
        };
        self.until(seen, |window| draws(window, seen) && !draws(window, away));
    }

    /// The projects are gone, and what is typed goes in the box.
    #[track_caller]
    fn is_in_the_box(&mut self, text: &str) {
        self.until("the end of the projects", |window| window.query_by_role(Role::TextInput).is_none());
        self.harness.run_steps(2);
        self.taps(text);
        let held = self.harness.get_by_role(Role::MultilineTextInput).value().unwrap_or_default();
        assert!(held.ends_with(text), "the box holds {held:?}");
    }
}

#[test]
fn ctrl_f_chooses_the_project_of_a_new_conversation() {
    let Some(core) = Core::paced("keys-project", 0) else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    for name in ["Garden", "Évier", "Old garden"] {
        core.quiet(name, 0);
    }
    let mut window = core.window();
    window.see("Project: site");
    // What is written is looked for at once, and asked for again the search keeps it.
    window.finds_a_project();
    window.taps("gard");
    window.key(Modifiers::COMMAND, Key::F);
    window.harness.run_steps(2);
    assert_eq!(window.in_field().as_deref(), Some("gard"));
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Project: Garden");
    window.is_in_the_box("First ");
    window.finds_a_project();
    window.taps("evi");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Project: Évier");
    window.is_in_the_box("then ");
    // By the arrows: the drafts are the first line of all.
    window.finds_a_project();
    window.key(Modifiers::NONE, Key::PageUp);
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Project: Drafts");
    window.is_in_the_box("last");
    window.finds_a_project();
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.key(Modifiers::NONE, Key::Enter);
    window.gone("Project: Drafts");
    window.is_in_the_box(".");
}

#[test]
fn a_project_that_is_not_there_is_not_chosen() {
    let Some(core) = Core::paced("keys-none", 0) else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let mut window = core.window();
    window.see("Project: site");
    window.finds_a_project();
    window.taps("xyzzy");
    window.key(Modifiers::NONE, Key::Enter);
    window.harness.run_steps(2);
    assert_eq!(window.in_field().as_deref(), Some("xyzzy"), "Enter had nothing to take");
    // Escape takes away what is written, then the search.
    window.key(Modifiers::NONE, Key::Escape);
    window.harness.run_steps(2);
    assert_eq!(window.in_field().as_deref(), Some(""));
    window.key(Modifiers::NONE, Key::Escape);
    window.is_in_the_box("Still here");
    window.see("Project: site");
}

#[test]
fn a_page_gives_way_to_what_the_keys_are_about() {
    let Some(core) = Core::paced("keys-page", 0) else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    fs::write(core.folder.join("site/list.txt"), "bread\n").unwrap();
    let mut window = core.window();
    window.click("Here");
    window.see("Hello from here");
    window.page("Appearance");
    window.see("Interface size");
    // The settings are asked for again: the page stays.
    window.key(Modifiers::COMMAND, Key::Comma);
    window.harness.run_steps(2);
    assert!(window.harness.query_by_label("Interface size").is_some());
    window.key(Modifiers::COMMAND, Key::F);
    window.see("Find in conversation");
    window.see("Hello from here");
    window.key(Modifiers::NONE, Key::Escape);
    // The files are shown both times, and not put away.
    for _ in 0..2 {
        window.page("Appearance");
        window.see("Interface size");
        window.key(BOTH, Key::F);
        window.see("list.txt");
        window.wait();
        window.see("list.txt");
    }
    // Escape leaves the page, wherever the keyboard is but in a text.
    window.page("Appearance");
    window.see("Interface size");
    window.key(Modifiers::NONE, Key::Tab);
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Hello from here");
}

#[test]
fn what_lies_over_the_window_has_its_keys() {
    let Some(core) = Core::paced("keys-over", 0) else { return };
    for (title, says) in [("One", "The first word"), ("Two", "The second word")] {
        core.rests(core.conversation(title, says));
    }
    let mut window = core.window();
    window.click("One");
    window.see("The first word");
    // The search has the arrows, and the keys that opened it close it.
    window.key(Modifiers::COMMAND, Key::K);
    window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.run_steps(2);
    window.key(Modifiers::ALT, Key::ArrowDown);
    window.key(Modifiers::ALT, Key::ArrowUp);
    window.key(Modifiers::ALT, Key::ArrowUp);
    window.key(Modifiers::COMMAND, Key::K);
    window.until("the end of the search", |window| window.query_by_role(Role::TextInput).is_none());
    window.wait();
    window.see("The first word");
    // What asks something keeps the window as it is.
    window.key(Modifiers::COMMAND, Key::N);
    window.see("Project: site");
    window.finds_a_project();
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Choose this folder");
    window.harness.run_steps(2);
    window.key(Modifiers::COMMAND, Key::Comma);
    window.wait();
    window.see("Choose this folder");
    window.see("Project: site");
}

#[test]
fn the_size_is_changed_by_its_keys_and_kept() {
    let Some(core) = Core::paced("keys-size", 0) else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let mut window = core.window();
    window.see("Project: site");
    window.key(Modifiers::COMMAND, Key::Minus);
    window.harness.run_steps(2);
    window.key(Modifiers::COMMAND, Key::Minus);
    core.keeps(|kept| kept["look"]["zoom"] == 80);
    window.key(Modifiers::COMMAND, Key::Equals);
    core.keeps(|kept| kept["look"]["zoom"] == 90);
    window.key(Modifiers::COMMAND, Key::Num0);
    core.keeps(|kept| kept["look"]["zoom"] == 100);
}

#[test]
fn a_terminal_says_that_it_needs_a_conversation() {
    let Some(core) = Core::paced("keys-shell", 0) else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let mut window = core.window();
    window.see("Project: site");
    window.key(Modifiers::COMMAND, Key::J);
    window.see("Open a conversation to use the terminal.");
}

#[test]
fn ctrl_f_finds_in_what_a_mochi_said() {
    let Some(core) = Core::paced("keys-mochi", 0) else { return };
    let mochi = core.mochi("Olive", None);
    core.rests(core.call::<mochis::Open>(json!({ "agentId": mochi })).thread_id);
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Olive's settings");
    window.key(Modifiers::COMMAND, Key::F);
    window.see("Find in conversation");
}

#[test]
fn alt_shows_the_numbers_of_the_conversations() {
    let Some(core) = Core::paced("keys-numbers", 0) else { return };
    for (title, says) in [("One", "The first word"), ("Two", "The second word")] {
        core.rests(core.conversation(title, says));
    }
    let mut window = core.window();
    window.see("One");
    window.see("Two");
    let before = [window.is_drawn("1"), window.is_drawn("2")];
    window.harness.event(Event::ModifiersChanged(Modifiers::ALT));
    window.harness.run_steps(2);
    assert_eq!([window.is_drawn("1"), window.is_drawn("2")], before.map(|count| count + 1));
    // The newest is over the others. One that comes meanwhile takes no number from them.
    core.rests(core.conversation("Three", "The third word"));
    window.see("Three");
    window.harness.event(Event::ModifiersChanged(Modifiers::ALT));
    window.key(Modifiers::ALT, Key::Num1);
    window.see("The second word");
    window.harness.event(Event::ModifiersChanged(Modifiers::NONE));
    window.harness.run_steps(2);
    assert_eq!(window.is_drawn("2"), before[1]);
}

#[test]
fn what_does_the_same_tells_the_keys() {
    let Some(core) = Core::paced("keys-hints", 0) else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let mut window = core.window();
    window.see("Project: site");
    let held = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
    for (button, key) in [("Search", "K"), ("New conversation", "N"), ("Settings", ",")] {
        window.hover(button);
        let keys = &*format!("{button} ({held}+{key})");
        window.until(keys, |window| window.query_by_label(keys).is_some());
    }
    window.taps("/mod");
    window.harness.run_steps(3);
    assert_eq!(window.is_drawn(&format!("{held}+Shift+M")), 1);
}

#[test]
fn escape_stops_a_loop_between_its_turns() {
    let Some(core) = Core::paced("keys-loop", 0) else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let mut window = core.window();
    window.click("Here");
    window.see("Hello from here");
    window.write("/loop 1h Look again");
    window.see("Pause");
    // The agent says again what it was asked.
    window.see("Iteration 1. Execute");
    window.gone("Stop");
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Resume");
}

#[test]
fn the_search_of_a_page_has_what_the_conversation_under_it_can_do() {
    let Some(core) = Core::paced("keys-under", 0) else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let mut window = core.window();
    window.click("Here");
    window.see("Hello from here");
    window.page("Appearance");
    window.see("Interface size");
    window.key(Modifiers::COMMAND, Key::K);
    // The page has a field of its own.
    window.until("the search", |window| window.query_all_by_role(Role::TextInput).count() > 1);
    window.harness.run_steps(2);
    window.taps("find in this");
    window.see("Find in this conversation");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Find in conversation");
    window.see("Hello from here");
}

#[test]
fn the_settings_are_searched_from_the_keyboard() {
    let Some(core) = Core::start("keys-settings") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let mut window = core.window();
    window.click("Here");
    window.see("Hello from here");
    window.key(Modifiers::COMMAND, Key::Comma);
    window.until("the search", |window| {
        let field = window.query_by_role_and_label(Role::TextInput, "Search settings");
        field.is_some_and(|field| field.accesskit_node().is_focused())
    });
    window.taps("conversations");
    let chosen = |window: &Window| {
        let on = |one: &Node| one.accesskit_node().is_selected() == Some(true);
        window.harness.query_all_by_role(Role::Button).find(on).and_then(|one| one.accesskit_node().label())
    };
    window.harness.run_steps(2);
    let first = chosen(&window).expect("the first that was found");
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.harness.run_steps(2);
    assert_ne!(chosen(&window).as_ref(), Some(&first));
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.harness.run_steps(2);
    assert_eq!(chosen(&window).as_ref(), Some(&first));
    // Escape empties the field, then leaves the settings.
    window.key(Modifiers::NONE, Key::Escape);
    window.harness.run_steps(2);
    assert_eq!(window.in_field().as_deref(), Some(""));
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Hello from here");
}

#[test]
fn home_and_end_go_to_the_ends_of_a_conversation() {
    let Some(core) = Core::paced("keys-ends", 0) else { return };
    let thread = core.conversation("Long", "The very first word");
    core.rests(thread);
    (1..20).for_each(|nth| core.goes_on(thread, &format!("Word {nth}")));
    let mut window = core.window();
    window.click("Long");
    // It opens at what nobody read, which is its beginning.
    window.has_in_view("The very first word", "Word 19");
    window.key(Modifiers::SHIFT, Key::F6);
    window.until("the keyboard on what was said", |window| {
        window.query_by(|node| node.is_focused()).is_some_and(|held| held.accesskit_node().role() == Role::Label)
    });
    window.has_in_view("Word 19", "The very first word");
    window.key(Modifiers::NONE, Key::Home);
    window.has_in_view("The very first word", "Word 19");
    window.key(Modifiers::NONE, Key::End);
    window.has_in_view("Word 19", "The very first word");
}
