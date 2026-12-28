//! The pictures that go with a prompt, from the box to the message, and what comes instead of a person.

use super::{Core, Window};
use egui::{ColorImage, Event, Key, Modifiers, Rect, accesskit::Role};
use egui_kittest::kittest::{self, NodeT, Queryable};
use std::sync::Arc;

/// Pastes a picture of this size.
fn paste(window: &mut Window, size: [usize; 2]) {
    let picture = ColorImage::filled(size, egui::Color32::from_rgb(40, 90, 160));
    window.harness.event(Event::PasteImage(Arc::new(picture)));
    window.harness.step();
}

/// Types this where the keyboard is.
fn puts(window: &mut Window, text: &str) {
    window.harness.event(Event::Text(text.into()));
    window.harness.step();
}

/// What is written in the box.
fn boxed(window: &Window) -> String {
    window.harness.get_by_role(Role::MultilineTextInput).value().unwrap_or_default()
}

/// Waits until the core has it.
fn kept(window: &mut Window, number: usize) {
    let name = format!("Preview [Image {number}]");
    window.until(&name, |window| window.query_by_role_and_label(Role::Button, &name).is_some());
}

/// Where the last thing of this name is.
fn place(window: &Window, role: Role, name: &str) -> Rect {
    window.harness.query_all_by_role_and_label(role, name).last().unwrap().rect()
}

#[test]
fn a_picture_has_its_name_in_the_text_and_both_go_together() {
    let Some(core) = Core::paced("named", 0) else { return };
    core.conversation("With pictures", "Ready");
    let mut window = core.window();
    window.click("With pictures");
    window.see("Ready");
    window.gone("Stop");
    puts(&mut window, "Look at");
    paste(&mut window, [40, 30]);
    paste(&mut window, [60, 20]);
    assert_eq!(boxed(&window), "Look at [Image 1] [Image 2] ");
    kept(&mut window, 1);
    kept(&mut window, 2);
    // A press opens it, with the other one after it.
    window.click("Preview [Image 1]");
    window.see("40 × 30");
    window.see("1 of 2");
    window.key(Modifiers::NONE, Key::ArrowRight);
    window.see("60 × 20");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("60 × 20");
    // The cross takes the first one and its name, and the second one is the first.
    let crosses = || kittest::By::new().role(Role::Button).label("Remove image.png");
    window.hit("the cross of the first", |window| window.query_all(crosses()).next().map(|cross| cross.rect()));
    window.gone("Preview [Image 2]");
    assert_eq!(boxed(&window).split_whitespace().collect::<Vec<_>>(), ["Look", "at", "[Image", "1]"]);
    window.click("Preview [Image 1]");
    window.see("60 × 20");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("60 × 20");
    // The space after its name, then all of the name: the picture goes with it.
    window.key(Modifiers::NONE, Key::Backspace);
    window.key(Modifiers::NONE, Key::Backspace);
    window.gone("Preview [Image 1]");
    assert_eq!(boxed(&window).trim_end(), "Look at");
}

#[test]
fn pictures_are_sent_on_a_line_and_each_opens() {
    let Some(core) = Core::paced("sent", 0) else { return };
    core.conversation("With pictures", "Ready");
    let mut window = core.window();
    window.click("With pictures");
    window.see("Ready");
    window.gone("Stop");
    puts(&mut window, "See");
    let sizes = [[400, 300], [300, 900], [900, 200]];
    for size in sizes {
        paste(&mut window, size);
    }
    (1..=3).for_each(|number| kept(&mut window, number));
    window.key(Modifiers::NONE, Key::Enter);
    let tiles = || kittest::By::new().role(Role::Button).label("image.png");
    window.until("the three pictures", |window| window.query_all(tiles()).count() == 3);
    window.gone("Stop");
    // The agent that repeats says what it was given: the names in the words, and the pictures in their order.
    let given = "[image image/png,";
    window.until("the three with the agent", |window| {
        let said = window.query_all_by_role(Role::Label).filter_map(|label| label.accesskit_node().value());
        said.map(|said| said.matches(given).count()).max() == Some(3)
    });
    window.see("See [Image 1] [Image 2] [Image 3]");
    let places: Vec<_> = window.harness.query_all(tiles()).map(|tile| tile.rect()).collect();
    assert!(places.iter().all(|tile| tile.height() == 90.0 && tile.top() == places[0].top()), "{places:?}");
    // Each in its shape, but for the ends of what is very tall or very wide.
    assert_eq!(places.iter().map(|tile| tile.width()).collect::<Vec<_>>(), [119.0, 55.0, 160.0]);
    // The name in the words opens the second one, among the three.
    let named = || kittest::By::new().role(Role::Link).label("[Image 2]");
    window.hit("the name of the second", |window| window.query_all(named()).next().map(|name| name.rect()));
    window.see("300 × 900");
    window.see("2 of 3");
}

#[test]
fn a_copied_name_brings_its_picture_where_it_is_pasted() {
    let Some(core) = Core::paced("copied", 0) else { return };
    core.conversation("One", "Ready one");
    core.conversation("Two", "Ready two");
    let mut window = core.window();
    window.click("One");
    window.see("Ready one");
    paste(&mut window, [40, 30]);
    kept(&mut window, 1);
    window.key(Modifiers::COMMAND, Key::A);
    window.harness.event(Event::Cut);
    window.harness.step();
    window.gone("Preview [Image 1]");
    assert_eq!(boxed(&window), "");
    window.click("Two");
    window.see("Ready two");
    paste(&mut window, [60, 20]);
    kept(&mut window, 1);
    window.harness.event(Event::Paste("[Image 1] ".into()));
    window.harness.step();
    kept(&mut window, 2);
    assert_eq!(boxed(&window), "[Image 1] [Image 2] ");
    window.click("Preview [Image 2]");
    window.see("40 × 30");
}

#[test]
fn an_undo_brings_the_pictures_back_with_their_names() {
    let Some(core) = Core::paced("undone", 0) else { return };
    core.conversation("With pictures", "Ready");
    let mut window = core.window();
    window.click("With pictures");
    window.see("Ready");
    window.gone("Stop");
    paste(&mut window, [40, 30]);
    paste(&mut window, [60, 20]);
    (1..=2).for_each(|number| kept(&mut window, number));
    let both = "[Image 1] [Image 2] ";
    // The first name is cut into: what was the second picture is the first.
    window.key(Modifiers::NONE, Key::Home);
    window.key(Modifiers::NONE, Key::Delete);
    window.gone("Preview [Image 2]");
    assert_eq!(boxed(&window), " [Image 1] ");
    window.key(Modifiers::COMMAND, Key::Z);
    kept(&mut window, 2);
    assert_eq!(boxed(&window), both);
    window.key(Modifiers::COMMAND, Key::Y);
    window.gone("Preview [Image 2]");
    assert_eq!(boxed(&window), " [Image 1] ");
    window.key(Modifiers::COMMAND, Key::Z);
    kept(&mut window, 2);
    // Each name means the picture it meant.
    window.click("Preview [Image 1]");
    window.see("40 × 30");
    window.see("1 of 2");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("40 × 30");
    // The cross of one is undone too.
    let crosses = || kittest::By::new().role(Role::Button).label("Remove image.png");
    window.hit("the cross of the first", |window| window.query_all(crosses()).next().map(|cross| cross.rect()));
    window.gone("Preview [Image 2]");
    window.key(Modifiers::COMMAND, Key::Z);
    kept(&mut window, 2);
    assert_eq!(boxed(&window), both);
    window.click("Preview [Image 1]");
    window.see("40 × 30");
}

#[test]
fn pictures_of_a_private_box_come_back_after_the_core_forgot_them() {
    let Some(core) = Core::paced("private-pictures", 0) else { return };
    let mut window = core.window();
    window.see("Project: Drafts");
    window.click("Incognito");
    window.see("are erased when you leave it");
    window.at_the_box();
    paste(&mut window, [40, 30]);
    kept(&mut window, 1);
    window.wait();
    window.key(Modifiers::COMMAND, Key::A);
    window.harness.event(Event::Cut);
    window.harness.step();
    window.gone("Preview [Image 1]");
    // The core hears that no box has it, and forgets it.
    window.wait();
    window.harness.event(Event::Paste("[Image 1] ".into()));
    window.harness.step();
    kept(&mut window, 1);
    window.wait();
    // The space after its name, then all of the name.
    window.key(Modifiers::NONE, Key::Backspace);
    window.key(Modifiers::NONE, Key::Backspace);
    window.gone("Preview [Image 1]");
    window.wait();
    window.key(Modifiers::COMMAND, Key::Z);
    kept(&mut window, 1);
    window.wait();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the picture with the agent", |window| {
        let mut said = window.query_all_by_role(Role::Label).filter_map(|label| label.accesskit_node().value());
        said.any(|said| said.contains("[image image/png,"))
    });
}

#[test]
fn a_picture_leaves_a_private_box_with_its_text() {
    let Some(core) = Core::paced("freed-pictures", 0) else { return };
    let mut window = core.window();
    window.see("Project: Drafts");
    window.click("Incognito");
    window.see("are erased when you leave it");
    window.at_the_box();
    paste(&mut window, [40, 30]);
    kept(&mut window, 1);
    window.wait();
    window.click("Incognito");
    window.gone("are erased when you leave it");
    kept(&mut window, 1);
    window.wait();
    window.at_the_box();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the picture with the agent", |window| {
        let mut said = window.query_all_by_role(Role::Label).filter_map(|label| label.accesskit_node().value());
        said.any(|said| said.contains("[image image/png,"))
    });
}

#[test]
fn what_waits_is_read_as_a_message_is() {
    let Some(core) = Core::start("waits") else { return };
    core.conversation("A slow one", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.click("A slow one");
    window.see("Stop");
    window.write("First of all");
    let first = "Edit this waiting message: First of all";
    window.see(first);
    // One line as high as those of the conversation, and its margins.
    let tall = place(&window, Role::Button, first).height();
    assert!((46.0..47.0).contains(&tall), "{tall} high");
    puts(&mut window, "And");
    paste(&mut window, [40, 30]);
    kept(&mut window, 1);
    window.key(Modifiers::NONE, Key::Enter);
    let second = "Edit this waiting message: And [Image 1]";
    window.see(second);
    let bubble = place(&window, Role::Button, second);
    assert!((94.0..95.0).contains(&bubble.height()), "its picture is under its words: {bubble}");
    // However many wait, the conversation still shows.
    for number in 0..12 {
        window.write(&format!("Then number {number}"));
        window.see(&format!("Edit this waiting message: Then number {number}"));
    }
    let foot = place(&window, Role::Button, "Send now");
    let above = window.harness.ctx.content_rect().height() * 0.4;
    let [top, bottom] =
        [first, "Edit this waiting message: Then number 11"].map(|name| place(&window, Role::Button, name).top());
    assert!(top > foot.top() - above && bottom > foot.top(), "from {top} to {bottom}, over {foot}");
}

#[test]
fn a_letter_is_never_its_envelope() {
    let Some(core) = Core::paced("letter", 0) else { return };
    let station = core.conversation("The station", "Here");
    core.rests(station);
    core.conversation("The bikes", &format!("/run boite send {station} How_many_are_there"));
    let mut window = core.window();
    window.click("The station");
    window.see("Received from The bikes");
    let said = window.harness.query_all_by_role(Role::Label).filter_map(|label| label.accesskit_node().value());
    // The agent that repeats says it after words of its own.
    let is_raw = |said: &String| said.starts_with("Boite agent coordination.") && said.contains("\"address\"");
    let raw: Vec<_> = said.filter(is_raw).collect();
    assert!(raw.is_empty(), "the envelope shows: {raw:?}");
}
