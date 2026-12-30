//! What a person opens beside a conversation.

use super::{Core, Window};
use api::turns;
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;
use std::fs;

#[test]
fn a_person_reads_a_file_beside_a_conversation() {
    let Some(core) = Core::start("beside") else { return };
    core.conversation("Read with me", "/tool one\nIt is in the notes");
    fs::create_dir_all(core.folder.join("site/notes")).unwrap();
    fs::write(core.folder.join("site/notes/today.md"), "# Bikes\n\nEleven at the station.").unwrap();
    let mut window = core.window();
    window.click("Read with me");
    window.see("Worked for");
    window.click("Panel");
    window.see("Open a panel");
    // Its letter, since nothing is being written.
    window.key(Modifiers::NONE, Key::F);
    window.click("notes");
    window.click("today.md");
    window.see("Eleven at the station.");
    window.click("Show the Markdown");
    let source = |window: &Harness<App>| window.query_by_label("File contents")?.accesskit_node().value();
    window.until("the source", |window| source(window).is_some_and(|text| text.starts_with("# Bikes")));
    window.key(Modifiers::COMMAND, Key::W);
    window.click("notes");
    window.key(Modifiers::COMMAND | Modifiers::ALT, Key::B);
    window.gone("Hide the panel");
    // It opens as it was left, here and in a window that begins.
    drop(window);
    let mut window = core.window();
    window.click("Panel");
    window.see("Filter the folders you opened");
}

#[test]
fn a_person_plans_what_there_is_to_do() {
    let Some(core) = Core::start("tasks") else { return };
    core.conversation("Plan it", "/tasks Count every bike; Oil the chains");
    let mut window = core.window();
    window.click("Plan it");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::K);
    // What was asked says them too: its agent wrote them down once they have their title.
    window.see("Agent tasks");
    window.see("Oil the chains");
    window.harness.get_by_role(Role::TextInput).focus();
    window.harness.step();
    window.harness.get_by_role(Role::TextInput).type_text("Paint the station");
    window.key(Modifiers::NONE, Key::Enter);
    // What a press turns over keeps the keyboard, and the arrows go from one part to the next.
    let is_on = |window: &Harness<App>, name: &str| {
        window.query_by_role_and_label(Role::Button, name).is_some_and(|button| button.is_focused())
    };
    window.see("Confirm it is done: Paint the station");
    window.harness.get_by_role_and_label(Role::Button, "Confirm it is done: Paint the station").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("its other name", |window| is_on(window, "Move back to open: Paint the station"));
    window.harness.get_by_role_and_label(Role::Button, "Project todos").focus();
    // The arrows are its own from the next frame on.
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.until("the part above", |window| is_on(window, "Agent tasks"));
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::K);
    window.gone("Hide the panel");
}

#[test]
fn a_narrow_window_puts_the_panel_over_the_conversation() {
    let Some(core) = Core::start("narrow") else { return };
    core.conversation("In a corner", "The first words");
    let mut window = core.window();
    window.click("In a corner");
    window.see("Worked for");
    window.harness.set_size(vec2(960.0, 700.0));
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    window.see("Filter the folders you opened");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Hide the panel");
    window.see("The first words");
}

#[test]
fn a_person_reads_what_two_agents_wrote_and_what_runs() {
    let Some(core) = Core::paced("between", 60) else { return };
    let station = core.conversation("The station", "Here");
    let mut window = core.window();
    // Its agent writes for some seconds, and stays after that since its conversation is in front.
    let long = "one more bike ".repeat(40);
    let bikes = core.conversation("The bikes", &format!("/run boite send {station} How many are there?\n{long}"));
    window.click("The bikes");
    window.click("Panel");
    window.see("Open a panel");
    window.key(Modifiers::NONE, Key::T);
    window.see("recorded");
    window.finds("wrote each");
    window.see("Sent to");
    window.click("Processes");
    // What it runs goes on until the person answers.
    core.rests(bikes);
    core.does::<turns::Start>(json!({ "threadId": bikes, "prompt": "/run boite secret ask KEY --why to_look" }));
    // The rail of the prompts says it too, on a button.
    let is_its = |row: &egui_kittest::Node, runs: bool| {
        let line = row.accesskit_node().label().unwrap_or_default();
        line.contains("secret ask KEY") && !line.starts_with("Go to message") && line.contains("live") == runs
    };
    window.until("its row", |window| window.query_all_by_role(Role::Button).any(|row| is_its(&row, true)));
    window.click("Decline");
    window.until("its end", |window| window.query_all_by_role(Role::Button).any(|row| is_its(&row, false)));
    // How they are followed is said, and why some may be missing.
    let tracked = if cfg!(windows) { "All child processes tracked" } else { "Limited process tracking" };
    window.click(tracked);
    window.see("this conversation launches");
}

/// With no room beside the page the panel is over it, and a press on what it leaves of the page puts it away.
#[test]
fn a_press_beside_a_panel_over_the_page_puts_it_away() {
    let Some(core) = Core::paced("over", 0) else { return };
    core.conversation("Pick one", "Here");
    let mut window = core.window();
    window.harness.set_size(vec2(820.0, 700.0));
    window.click("Pick one");
    window.see("Worked for");
    window.click("Panel");
    window.see("Hide the panel");
    // What is under does not take the press.
    let beside = egui::Rect::from_center_size(egui::pos2(330.0, 400.0), vec2(2.0, 2.0));
    window.hit("beside the panel", |_| Some(beside));
    window.gone("Hide the panel");
    window.see("Worked for");
}

#[test]
fn a_person_has_the_panel_float_and_brings_it_back() {
    let Some(core) = Core::paced("float", 0) else { return };
    core.conversation("Pick one", "Here");
    let mut window = core.window();
    window.click("Pick one");
    window.see("Worked for");
    window.click("Panel");
    window.key(Modifiers::NONE, Key::F);
    window.see("Filter the folders you opened");
    window.click("Float inside the app");
    window.see("Return to panel");
    let place = |window: &Window| window.harness.get_by_label("Move the floating panel").rect();
    let first = place(&window);
    // By the keyboard, then by the pointer, and never out of the page.
    window.harness.get_by_label("Move the floating panel").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowLeft);
    window.harness.step();
    assert_eq!(place(&window).left(), first.left() - 16.0);
    let from = place(&window).center();
    window.harness.drag_at(from);
    window.harness.step();
    window.harness.hover_at(from + vec2(30.0, 20.0));
    window.harness.step();
    window.harness.drop_at(from + vec2(30.0, 20.0));
    window.harness.step();
    window.harness.step();
    assert_eq!(place(&window).min, first.min + vec2(14.0, 20.0));
    window.see("Filter the folders you opened");
    window.click("Return to panel");
    window.see("Float inside the app");
    window.gone("Move the floating panel");
}

impl Window<'_> {
    fn seeks(&mut self, sought: &str) {
        self.click("Open a panel");
        self.see("Find a panel");
        self.harness.step();
        self.harness.get_by_role_and_label(Role::TextInput, "Find a panel").type_text(sought);
        self.harness.step();
    }

    /// Opens a surface by some of what is said of it.
    pub(super) fn finds(&mut self, sought: &str) {
        self.seeks(sought);
        self.key(Modifiers::NONE, Key::Enter);
    }

    /// The second button on what has this name.
    pub(super) fn beside(&mut self, name: &str) {
        let place =
            |window: &Harness<App>| window.query_by_role_and_label(Role::Button, name).map(|button| button.rect());
        self.until(name, |window| place(window).is_some());
        // The panel it is on may still be on its way.
        let mut before = None;
        while place(&self.harness) != before {
            before = place(&self.harness);
            self.harness.step();
        }
        self.harness.get_by_role_and_label(Role::Button, name).click_secondary();
        self.harness.step();
        self.harness.step();
    }
}

#[test]
fn a_person_finds_a_surface_and_closes_those_around_it() {
    let Some(core) = Core::paced("switcher", 0) else { return };
    core.conversation("Pick one", "Here");
    let mut window = core.window();
    window.click("Pick one");
    window.see("Worked for");
    window.click("Panel");
    window.key(Modifiers::NONE, Key::F);
    window.see("Filter the folders you opened");
    // By what it holds, whatever its capitals.
    window.finds("PROGRAMS this");
    window.see("Close Processes");
    window.click("Open a panel");
    window.see("Customize");
    window.wait();
    // The name of the group has its place between the field and the first line.
    let field = window.harness.get_by_role_and_label(Role::TextInput, "Find a panel").rect();
    let named = window.harness.get_all_by_label("Processes").map(|line| line.rect());
    let line = named.max_by(|one, other| one.width().total_cmp(&other.width())).unwrap();
    assert!(line.top() >= field.bottom() + 30.0, "{line} under {field}");
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Close Changes");
    window.beside("Files");
    window.click("Close to the right");
    window.gone("Changes");
    window.see("Filter the folders you opened");
    // One that is put away is still named by who looks for it, and comes back.
    window.click("Close Files");
    window.click("Panel");
    window.beside("Messages");
    window.click("Hide this button");
    window.gone("Messages");
    window.seeks("messages");
    window.see("Messages is hidden from this list.");
    window.click("Customize");
    let choice =
        |window: &Harness<App>| window.query_by_role_and_label(Role::CheckBox, "Messages").map(|choice| choice.rect());
    window.hit("Messages", choice);
    window.key(Modifiers::NONE, Key::Escape);
    window.until("its tile", |window| window.query_by_role_and_label(Role::Button, "Messages").is_some());
}

#[test]
fn a_person_finds_who_a_conversation_is_linked_with() {
    let Some(core) = Core::paced("switcher-links", 0) else { return };
    core.conversation("Pick one", "Here");
    let mut window = core.window();
    window.click("Pick one");
    window.see("Worked for");
    window.click("Panel");
    window.key(Modifiers::NONE, Key::F);
    window.see("Filter the folders you opened");
    window.finds("other agents find");
    window.see("Close Messages");
    window.see("Other agents here and on linked machines can find this conversation, read it and message it.");
}

#[test]
fn a_person_looks_closely_at_a_picture() {
    let Some(core) = Core::paced("picture", 0) else { return };
    let (wide, tall) = (1600_u32, 1000_u32);
    image::RgbImage::from_fn(wide, tall, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 90]))
        .save(core.folder.join("site/station.png"))
        .unwrap();
    core.conversation("Look at it", "Here");
    let mut window = core.window();
    window.click("Look at it");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    window.click("station.png");
    window.see("The picture of this file");
    window.click("1:1");
    window.click("Zoom in");
    window.click("Fit");
    window.harness.get_by_label("The picture of this file").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Plus);
    window.key(Modifiers::NONE, Key::Num0);
}

#[test]
fn a_person_finds_a_file_in_a_closed_folder_and_tells_the_agent() {
    let Some(core) = Core::paced("tree", 0) else { return };
    let site = core.folder.join("site");
    for path in ["shed/tools/oil.txt", "shed/wheel.txt", "bell.txt", "node_modules/oil/index.js"] {
        fs::create_dir_all(site.join(path).parent().unwrap()).unwrap();
        fs::write(site.join(path), "one\n").unwrap();
    }
    core.conversation("In the shed", "Here");
    let mut window = core.window();
    window.click("In the shed");
    window.see("Worked for");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    window.see("bell.txt");
    // By the keyboard: into the folder, down in it, out of it.
    let button = |window: &Harness<App>, name: &str| {
        window.query_by_role_and_label(Role::Button, name).is_some_and(|button| button.is_focused())
    };
    window.harness.get_by_role_and_label(Role::Button, "shed").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowRight);
    window.see("wheel.txt");
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.until("the row below", |window| button(window, "tools"));
    window.key(Modifiers::NONE, Key::ArrowLeft);
    window.until("the folder", |window| button(window, "shed"));
    window.key(Modifiers::NONE, Key::ArrowLeft);
    window.gone("wheel.txt");
    window.key(Modifiers::NONE, Key::End);
    // A file that no open folder has is found in the whole project, but not in what was installed.
    window.harness.get_by_role_and_label(Role::TextInput, "Filter the folders you opened").focus();
    window.harness.step();
    window.harness.get_by_role_and_label(Role::TextInput, "Filter the folders you opened").type_text("oil");
    window.click("Search the whole project");
    window.see("oil.txt");
    assert!(window.harness.query_by_label("index.js").is_none());
    window.beside("oil.txt");
    window.click("Add to message");
    let written = |window: &Harness<App>| window.get_by_role(Role::MultilineTextInput).value().unwrap_or_default();
    window.until("the mention", |window| written(window) == "@shed/tools/oil.txt ");
    // The folder too, by the pointer, to the box.
    let from = window.harness.get_by_role_and_label(Role::Button, "tools").rect().center();
    let to = window.harness.get_by_role(Role::MultilineTextInput).rect().center();
    let press = |pos, pressed| {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        Event::PointerButton { pos, button, pressed, modifiers }
    };
    window.harness.event(Event::PointerMoved(from));
    window.harness.step();
    window.harness.event(press(from, true));
    window.harness.step();
    for share in [0.2, 0.6, 1.0] {
        window.harness.event(Event::PointerMoved(from + (to - from) * share));
        window.harness.step();
    }
    window.harness.event(press(to, false));
    window.harness.step();
    window.until("both", |window| written(window) == "@shed/tools/oil.txt @shed/tools ");
}

/// The window has a panel of the usual width where the one from before took more than the conversation.
#[test]
fn a_panel_from_before_leaves_the_conversation_its_room() {
    let Some(core) = Core::start("panel-wide") else { return };
    core.conversation("Look beside", "Hello");
    let path = core.folder.join("data/window.json");
    fs::write(
        &path,
        json!({ "toured": 8, "habits": { "settled": true }, "wide": 440.0, "panel": { "wide": 1033.0 } }).to_string(),
    )
    .unwrap();
    let mut window = core.window();
    window.click("Look beside");
    window.see("Hello");
    window.harness.set_size(vec2(2388.0, 1347.0));
    window.wait();
    window.click("Panel");
    window.see("Open a panel");
    window.wait();
    const EDGE: &str = "Resize the panel. Double-click for the default width";
    let edge = |window: &Window| 2388.0 - window.harness.get_by_role_and_label(Role::Splitter, EDGE).rect().right();
    assert!((edge(&window) - 428.0).abs() < 2.0, "{}", edge(&window));
}
