//! The way back through what was on screen, and the page where the settings open.

use super::{Core, Window};
use api::threads;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role, pos2};
use egui_kittest::kittest::Queryable;
use serde_json::json;

impl Window<'_> {
    /// Presses one of the two buttons at the side of a mouse, over the middle of the window.
    fn side(&mut self, button: PointerButton) {
        let pos = pos2(700.0, 400.0);
        self.harness.event(Event::PointerMoved(pos));
        for pressed in [true, false] {
            self.harness.event(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
        }
        self.harness.step();
    }

    fn is_searched(&mut self) {
        self.until("the keyboard in the search", |window| {
            window.query_by_role_and_label(Role::TextInput, "Search settings").is_some_and(|field| field.is_focused())
        });
    }
}

#[test]
fn the_side_buttons_of_a_mouse_go_back_and_forth() {
    let Some(core) = Core::paced("side", 0) else { return };
    let gone = core.conversation("Second", "The words of the second");
    for (title, said) in [("First", "The words of the first"), ("Third", "The words of the third")] {
        core.rests(core.conversation(title, said));
    }
    core.rests(gone);
    let mut window = core.window();
    for (title, said) in [("First", "the first"), ("Second", "the second"), ("Third", "the third")] {
        window.click(title);
        window.see(&format!("The words of {said}"));
    }
    window.side(PointerButton::Extra1);
    window.see("The words of the second");
    window.side(PointerButton::Extra2);
    window.see("The words of the third");
    // A page of the settings is a place like another.
    window.page("Keyboard");
    window.page("Usage");
    window.gone("Shortcuts file");
    window.side(PointerButton::Extra1);
    window.see("Shortcuts file");
    window.side(PointerButton::Extra1);
    window.see("Agents");
    window.side(PointerButton::Extra1);
    window.see("The words of the third");
    // What was deleted since is no place to come back to.
    core.call::<threads::Remove>(json!({ "threadId": gone }));
    window.gone("Second");
    window.side(PointerButton::Extra1);
    window.see("The words of the first");
}

#[test]
fn one_step_leaves_the_settings_whatever_pages_were_seen() {
    let Some(core) = Core::paced("leaves-settings", 0) else { return };
    core.rests(core.conversation("First", "The words of the first"));
    let mut window = core.window();
    window.click("First");
    window.see("The words of the first");
    window.page("Keyboard");
    window.page("Usage");
    window.click("Back to conversations");
    window.see("The words of the first");
    // Escape does it too, from the search where the keyboard is.
    window.click("Settings");
    window.is_searched();
    window.key(Modifiers::NONE, Key::Escape);
    window.see("The words of the first");
}

#[test]
fn the_settings_open_on_a_tile_for_each_page_and_on_their_search() {
    let Some(core) = Core::paced("tiles", 0) else { return };
    let mut window = core.window();
    window.until("the way in", |window| window.query_by_label("Settings").is_some());
    window.click("Settings");
    window.is_searched();
    // Those that have a state say it.
    for tile in ["Voice, Not set up", "Appearance, System · English", "Providers, 1 connected"] {
        window.until(tile, |window| window.query_by_role_and_label(Role::Button, tile).is_some());
    }
    let twice = |name: &'static str| {
        move |window: &egui_kittest::Harness<app::App>| {
            window.query_all_by_role_and_label(Role::Button, name).count() == 2
        }
    };
    for name in ["General", "Keyboard", "MCP Servers", "Browser", "Machines and updates", "Diagnostics"] {
        window.until(name, twice(name));
    }
    // What is found is listed in the place of the tiles, and the arrows choose what Enter opens.
    let field = |window: &Window, text: &str| {
        window.harness.get_by_role_and_label(Role::TextInput, "Search settings").type_text(text);
    };
    field(&window, "notifications");
    window.gone("Voice, Not set up");
    window.see("Approvals");
    field(&window, " approvals");
    window.gone("Questions");
    window.key(Modifiers::NONE, Key::Escape);
    window.see("Voice, Not set up");
    field(&window, "keyboard");
    window.until("the first", twice("Keyboard"));
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Shortcuts file");
    // The tile of a page opens it.
    window.click("Home");
    window.click("Voice, Not set up");
    window.gone("Appearance, System · English");
    window.see("Engine");
}
