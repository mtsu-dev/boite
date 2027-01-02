//! The pictures that go with a prompt, from the box to the message, and what comes instead of a person.

use super::{Core, Window};
use api::{ThreadId, messages, threads, turns};
use app::App;
use egui::{ColorImage, Event, Key, Modifiers, Rect, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{self, NodeT, Queryable},
};
use rusqlite::Connection;
use serde_json::{from_value, json};
use std::{sync::Arc, time::Duration};

const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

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

/// Pastes a picture of a screen that weighs a lot however it is written: each small square has its own color.
fn paste_heavy(window: &mut Window, seed: u32) {
    let ([width, height], square) = ([1600, 1000], 2);
    let mut last = 0x9e37_79b9_u32 ^ seed;
    let colors: Vec<_> = std::iter::repeat_with(|| {
        last ^= last << 13;
        last ^= last >> 17;
        last ^= last << 5;
        let [red, green, blue, _] = last.to_le_bytes();
        egui::Color32::from_rgb(red, green, blue)
    })
    .take(width / square * height / square)
    .collect();
    let pixels = (0..width * height).map(|at| colors[at / width / square * (width / square) + at % width / square]);
    let picture = ColorImage::new([width, height], pixels.collect());
    window.harness.event(Event::PasteImage(Arc::new(picture)));
    window.harness.step();
}

/// How many pictures the agent that repeats was given with each prompt of this conversation that had some.
fn given(core: &Core, thread: ThreadId) -> Vec<usize> {
    let asked = from_value(json!({ "threadId": thread, "from": 0, "limit": 100 })).unwrap();
    let page = core.runtime.block_on(core.client.call::<messages::List>(&asked)).unwrap();
    let said = serde_json::to_value(page).unwrap()["messages"].as_array().unwrap().clone();
    let counts = said.iter().map(|message| message.to_string().matches("[image image/").count());
    counts.filter(|count| *count > 0).collect()
}

#[test]
fn pictures_that_are_too_heavy_together_are_made_lighter_and_go() {
    let Some(core) = Core::paced("heavy", 0) else { return };
    // The first ones are for the one that is not in view any more.
    let boxes = [("With pictures", 10), ("Elsewhere", 1)];
    let threads = boxes.map(|(title, count)| (core.conversation(title, &format!("Ready {title}")), count));
    let mut window = core.window();
    for (title, count) in boxes {
        window.click(title);
        window.see(&format!("Ready {title}"));
        window.gone("Stop");
        puts(&mut window, "See");
        (0..count).for_each(|seed| paste_heavy(&mut window, seed));
        // Nobody waits for them, nor stays there until they are gone.
        window.key(Modifiers::NONE, Key::Enter);
        assert!(boxed(&window).starts_with("See [Image 1]"), "they are not read yet");
    }
    for (thread, count) in threads {
        window.until("all of them with the agent", |window| {
            let says = |words| window.query_all_by_label_contains(words).next().is_some();
            assert!(!says("one turn may carry"), "the core refused them");
            given(&core, thread).last() == Some(&(count as usize))
        });
    }
    window.wait();
    threads.into_iter().for_each(|(thread, count)| assert_eq!(given(&core, thread), [count as usize], "it went once"));
}

#[test]
fn a_window_that_closes_while_its_pictures_are_made_lighter_keeps_them() {
    let Some(core) = Core::paced("heavy-closed", 0) else { return };
    core.conversation("With pictures", "Ready");
    let mut window = core.window();
    window.click("With pictures");
    window.see("Ready");
    window.gone("Stop");
    let count = 10;
    (0..count).for_each(|seed| paste_heavy(&mut window, seed));
    window.leaves();
    let mut window = core.window();
    (1..=count as usize).for_each(|number| kept(&mut window, number));
    // They are as heavy as they were given: they are made lighter now, and go.
    window.at_the_box();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("all of them with the agent", |window| {
        let mut said = window.query_all_by_role(Role::Label).filter_map(|label| label.accesskit_node().value());
        said.any(|said| said.matches("[image image/").count() == count as usize)
    });
}

#[test]
fn a_conversation_begins_though_the_window_hides_while_its_picture_is_read() {
    let Some(core) = Core::paced("heavy-hidden", 0) else { return };
    let mut window = core.window();
    window.see("Project: Drafts");
    window.at_the_box();
    puts(&mut window, "See");
    (0..2).for_each(|seed| paste_heavy(&mut window, seed));
    window.key(Modifiers::NONE, Key::Enter);
    assert!(boxed(&window).starts_with("See [Image 1]"), "they are not read yet");
    let begun = || {
        let all = core.does::<threads::List>(json!({})).read().unwrap();
        all.iter().map(|thread| thread.id).collect::<Vec<_>>()
    };
    window
        .hides_until("the pictures with the agent", || matches!(begun()[..], [thread] if given(&core, thread) == [2]));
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
    assert!((50.0..51.0).contains(&tall), "{tall} high");
    puts(&mut window, "And");
    paste(&mut window, [40, 30]);
    kept(&mut window, 1);
    window.key(Modifiers::NONE, Key::Enter);
    let second = "Edit this waiting message: And [Image 1]";
    window.see(second);
    let bubble = place(&window, Role::Button, second);
    assert!((100.0..101.0).contains(&bubble.height()), "its picture is under its words: {bubble}");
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
    // Its agent repeats what it is given: the envelope is its answer, and shows nowhere else.
    let raw = |window: &Harness<App>| {
        let said = window.query_all_by_role(Role::Label).filter_map(|label| label.accesskit_node().value());
        said.filter(|said| said.starts_with("Boite agent coordination.") && said.contains("\"address\"")).count()
    };
    window.until("what its agent repeats", |window| raw(window) > 0);
    core.rests(station);
    window.wait();
    assert_eq!(raw(&window.harness), 1, "the envelope shows beside the letter");
}

/// As a clean-up leaves the parts of this kind.
fn fade(core: &Core, kind: &str, change: &str) {
    let journal = Connection::open(core.folder.join("data/boite.db")).unwrap();
    journal.busy_timeout(Duration::from_secs(5)).unwrap();
    let sql = format!("UPDATE parts SET body = NULL, head = {change} WHERE head ->> 'type' = ?1");
    assert_eq!(journal.execute(&sql, [kind]).unwrap(), 1, "{kind}");
}

#[test]
fn what_is_no_longer_kept_says_so_in_its_place() {
    let Some(core) = Core::paced("gone", 0) else { return };
    let thread = core.conversation("Old", "/show diff\nIt is done.");
    core.rests(thread);
    let pixel = json!({ "kind": "image", "mimeType": "image/png", "data": PIXEL, "name": "dot.png" });
    let asked = from_value(json!({ "threadId": thread, "prompt": "See", "attachments": [pixel] })).unwrap();
    core.runtime.block_on(core.client.call::<turns::Start>(&asked)).unwrap();
    core.rests(thread);
    let texts = "'$.documents[0].oldText', '', '$.documents[0].newText', ''";
    fade(&core, "tool", &format!("json_set(head, '$.gone', 'details', '$.output', NULL, {texts})"));
    fade(&core, "image", "json_set(json_remove(head, '$.dataDeferred'), '$.gone', json('true'), '$.data', '')");

    let mut window = core.window();
    window.click("Old");
    window.see("dot.png. Boite no longer keeps this picture");
    assert!(window.harness.query_by_role_and_label(Role::Button, "dot.png").is_none(), "nothing opens");
    window.click("Show diff");
    window.see("Boite no longer keeps the details of this step");
}
