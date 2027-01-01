//! What a person writes in the files of a conversation, and what they do with a project from the keyboard.

use super::{Core, Window};
use api::projects;
use app::App;
use egui::{Event, Key, MissingGlyphPolicy, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use std::{fs, path::PathBuf};

const SITE: &str = "bread\nmilk\n";
const FIELD: &str = "File contents";

/// The field of the file, which holds all of its text.
pub fn text_of(window: &Harness<App>) -> Option<String> {
    window.query_by_role_and_label(Role::MultilineTextInput, FIELD)?.accesskit_node().value()
}

impl Core {
    /// A conversation with this file in its folder.
    pub fn with_file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        self.conversation("Write with me", "It is in the list");
        let path = self.folder.join("site").join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// A window where it is open.
    pub fn reads(&self, name: &str) -> Window<'_> {
        let mut window = self.window();
        window.opens_file(name);
        window
    }
}

impl Window<'_> {
    fn opens_file(&mut self, name: &str) {
        self.click("Write with me");
        self.see("It is in the list");
        self.click("Panel");
        self.see("Open a panel");
        self.key(Modifiers::NONE, Key::F);
        self.click(name);
    }

    /// Types at the start of the file, one frame before anything else is done with it.
    pub fn writes(&mut self, text: &str) {
        self.until("the file", |window| text_of(window).is_some());
        self.harness.get_by_role_and_label(Role::MultilineTextInput, FIELD).focus();
        self.harness.step();
        self.key(Modifiers::CTRL, Key::Home);
        self.harness.event(Event::Text(text.into()));
        self.harness.step();
        self.see("Unsaved changes");
    }

    /// Both in one frame: the core has no time to answer between them.
    fn saves_and_closes(&mut self) {
        let press =
            |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
        self.harness.input_mut().events.extend([press(Key::S), press(Key::W)]);
        self.harness.step();
    }

    /// Closes the window as a system does, which tells it first.
    pub(super) fn leaves(mut self) {
        eframe::App::on_exit(self.harness.state_mut(), None);
    }
}

#[test]
fn what_is_typed_in_a_file_stays_until_it_is_saved_or_given_up() {
    let Some(core) = Core::start("typed") else { return };
    let list = core.with_file("list.txt", SITE.as_bytes());
    let mut window = core.reads("list.txt");
    window.writes("eggs\n");
    window.leaves();
    // Another window finds it, with the file as it was.
    let mut window = core.window();
    window.until("the text of before", |window| text_of(window).as_deref() == Some("eggs\nbread\nmilk\n"));
    window.see("Unsaved changes");
    assert_eq!(fs::read_to_string(&list).unwrap(), SITE);
    // Its tab asks before it closes.
    window.click("Close list.txt");
    window.see("Close list.txt without saving?");
    window.click("Cancel");
    window.until("the end of the question", |window| {
        window.query_all_by_label_contains("without saving?").next().is_none()
    });
    assert_eq!(text_of(&window.harness).as_deref(), Some("eggs\nbread\nmilk\n"));
    window.key(Modifiers::COMMAND, Key::W);
    window.click("Close without saving");
    window.gone("Close list.txt");
    window.leaves();
    // The panel is open still, with nothing in it.
    let mut window = core.window();
    window.see("Open a panel");
    window.key(Modifiers::NONE, Key::F);
    window.click("list.txt");
    window.until("the file as it is", |window| text_of(window).as_deref() == Some(SITE));
    assert!(window.harness.query_by_label("Unsaved changes").is_none());
}

#[test]
fn a_file_is_saved_though_its_tab_closes_at_once() {
    let Some(core) = Core::start("closes") else { return };
    let list = core.with_file("list.txt", SITE.as_bytes());
    let mut window = core.reads("list.txt");
    window.writes("eggs\n");
    window.saves_and_closes();
    window.until("the file on the disk", |_| fs::read_to_string(&list).unwrap() == "eggs\nbread\nmilk\n");
    window.gone("Close list.txt");
    // What stands in the way is said where the person is.
    window.click("list.txt");
    window.writes("tea\n");
    fs::write(&list, "coffee\n").unwrap();
    window.saves_and_closes();
    window.see("list.txt changed on the disk since you opened it. Nothing was saved.");
    assert_eq!(fs::read_to_string(&list).unwrap(), "coffee\n");
    window.click("list.txt");
    window.until("what was typed", |window| text_of(window).is_some_and(|text| text.starts_with("tea\neggs\n")));
    window.see("Save mine");
}

#[test]
fn a_person_changes_a_file_that_somebody_else_writes_too() {
    let Some(core) = Core::start("saves") else { return };
    core.conversation("Write with me", "It is in the list");
    core.conversation("Another one", "Something else");
    let list = core.folder.join("site/list.txt");
    fs::write(&list, "bread\r\nmilk\r\n").unwrap();
    let mut window = core.window();
    window.click("Write with me");
    window.see("It is in the list");
    window.click("Panel");
    window.see("Open a panel");
    window.key(Modifiers::NONE, Key::F);
    window.click("list.txt");
    let says = |text: &str| fs::read_to_string(&list).unwrap() == text;
    // It is saved by its key, with the ends of lines it had.
    window.writes("eggs\n");
    window.key(Modifiers::COMMAND, Key::S);
    window.until("the file on the disk", |_| says("eggs\r\nbread\r\nmilk\r\n"));
    window.gone("Unsaved changes");
    // Somebody else writes it while the person types: nothing is lost on either side until they choose.
    window.writes("tea\n");
    fs::write(&list, "coffee\n").unwrap();
    window.click("Save");
    window.see("Nothing was saved.");
    assert!(says("coffee\n"));
    window.click("Toggle the sidebar");
    window.fits(&["Save mine", "Take the new one"]);
    window.click("Toggle the sidebar");
    window.click("Take the new one");
    window.until("the new one", |window| text_of(window).as_deref() == Some("coffee\n"));
    window.gone("Unsaved changes");
    // What is typed waits in its conversation, and says at once what came while the person was away.
    window.writes("tea\n");
    window.click("Another one");
    window.see("Something else");
    fs::write(&list, "juice\n").unwrap();
    window.click("Write with me");
    window.see("Nothing was saved.");
    assert_eq!(text_of(&window.harness).as_deref(), Some("tea\ncoffee\n"));
    window.click("Save mine");
    window.until("mine on the disk", |_| says("tea\ncoffee\n"));
    window.gone("Unsaved changes");
    // One that went is written again only once the person says so.
    window.writes("rice\n");
    fs::remove_file(&list).unwrap();
    window.click("Save");
    window.see("Nothing was saved.");
    assert!(!list.exists());
    window.click("Save mine");
    window.until("the file again", |_| list.exists() && says("rice\ntea\ncoffee\n"));
}

#[test]
fn what_is_typed_comes_back_with_its_conversation() {
    let Some(core) = Core::start("restored") else { return };
    core.with_file("list.txt", SITE.as_bytes());
    core.conversation("Another one", "Something else");
    let mut window = core.reads("list.txt");
    window.writes("eggs\n");
    window.click("Another one");
    window.see("Something else");
    window.hover("Write with me");
    window.click("Conversation actions");
    window.click("Delete");
    window.press("Delete \"Write with me\"");
    window.see("Deleted \"Write with me\". Restore it from");
    window.click("Undo");
    window.see("It is in the list");
    window.until("what was typed", |window| text_of(window).as_deref() == Some("eggs\nbread\nmilk\n"));
    window.see("Unsaved changes");
}

#[test]
fn a_text_that_is_not_in_utf_8_is_only_read() {
    let Some(core) = Core::start("latin") else { return };
    core.with_file("menu.txt", b"caf\xe9\nth\xe9\n");
    let mut window = core.window();
    // The tests stop at a sign that no font has. The window draws a box in its place.
    window.harness.ctx.set_missing_glyph_policy(MissingGlyphPolicy::Tofu);
    window.opens_file("menu.txt");
    window.see("This file is not in UTF-8: it can only be read here.");
    window.see("Download this file");
    assert_eq!(text_of(&window.harness), None);
    assert!(window.harness.query_by_label("Save").is_none());
}

#[test]
fn a_menu_of_the_keyboard_stays_while_the_list_moves() {
    let Some(core) = Core::start("menus") else { return };
    core.rests(core.conversation("The first one", "Something said here"));
    // A project where nothing was said yet is under it.
    fs::create_dir(core.folder.join("yard")).unwrap();
    let params = projects::AddParams { path: core.folder.join("yard").display().to_string(), name: None };
    core.runtime.block_on(core.client.call::<projects::Add>(&params)).unwrap();
    let mut window = core.window();
    let place = |window: &Harness<App>, name: &str| Some(window.query_by_role_and_label(Role::Button, name)?.rect());
    window.see("The first one");
    // The one that is in view is in the list, and not among those that have none.
    window.click("Project: site");
    window.click("yard");
    window.see("Project: yard");
    window.at_the_box();
    window.until("the project", |window| place(window, "yard").is_some());
    window.harness.get_by_role_and_label(Role::Button, "yard").focus();
    window.harness.run_steps(2);
    window.key(Modifiers::SHIFT, Key::F10);
    window.until("the menu", |window| place(window, "Manage project").is_some());
    window.harness.run_steps(2);
    let [row, line] = ["yard", "Manage project"].map(|name| place(&window.harness, name));
    // Another device begins a conversation, whose line comes over the project.
    core.conversation("From a phone", "Something else");
    window.until("the row elsewhere", |window| place(window, "yard") != row);
    assert_eq!(place(&window.harness, "Manage project"), line, "it is where the person saw it");
    window.click("Manage project");
    window.see("Windows that agents may see");
}
