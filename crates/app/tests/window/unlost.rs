//! What a person wrote is never lost without a word, whatever the core answers and whenever it does.

use super::{
    Core, STUCK, Window, commands,
    composer::{give, throw},
    kept::Road,
};
use api::{
    branches::Fork,
    composer::{List, Put, Record},
    projects::Add,
    threads::{Get, Thread, Update},
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{self, Queryable};
use serde_json::{json, to_value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    time::Instant,
};

const EDITS: &str = "Editing a sent message";
const ASIDE: &str = "Text stashed";

fn holds(window: &mut Window, text: &str) {
    window.until(&format!("{text:?} in the box"), |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.is_some_and(|field| field.value().unwrap_or_default() == text)
    });
}

/// Puts the keyboard in the box, and writes there.
pub(super) fn types(window: &mut Window, text: &str) {
    window.harness.get_by_role(Role::MultilineTextInput).type_text(text);
    window.harness.step();
}

fn erase(window: &mut Window) {
    window.key(Modifiers::COMMAND, Key::A);
    window.key(Modifiers::NONE, Key::Backspace);
}

/// Up to the last prompt, which is replaced by what is sent next.
fn recall(window: &mut Window, text: &str) {
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowUp);
    holds(window, text);
    window.see(EDITS);
}

/// The record of the box with this text, once the core has it.
fn kept(core: &Core, window: &mut Window, text: &str) -> serde_json::Value {
    let start = Instant::now();
    loop {
        window.wait();
        let records = core.does::<List>(json!({})).read().unwrap();
        let written = |record: &&Record| record.value.as_ref().is_some_and(|value| value.input.text == text);
        if let Some(record) = records.iter().find(written) {
            return to_value(record).unwrap();
        }
        assert!(start.elapsed() < STUCK, "the core never had {text:?}");
    }
}

fn said(text: &str) -> kittest::By<'_> {
    kittest::By::new().role(Role::Label).label_contains(text)
}

#[test]
fn a_second_one_that_is_taken_back_does_not_lose_the_first() {
    let Some(core) = Core::start("unlost-queue") else { return };
    core.conversation("A slow one", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.click("A slow one");
    window.see("Stop");
    window.write("First of all");
    window.write("Then this");
    window.see("Edit this waiting message: First of all");
    window.click("Edit this waiting message: Then this");
    holds(&mut window, "Then this");
    // Erased, it waits as it did, and the arrow takes it again.
    erase(&mut window);
    holds(&mut window, "");
    window.key(Modifiers::NONE, Key::ArrowUp);
    holds(&mut window, "Then this");
    window.see("Edit this waiting message: First of all");
    window.click("Edit this waiting message: First of all");
    holds(&mut window, "First of all\nThen this");
    window.key(Modifiers::NONE, Key::Escape);
    window.harness.run_steps(3);
    holds(&mut window, "First of all\nThen this");
}

#[test]
fn what_replaces_a_prompt_goes_whatever_is_pressed_meanwhile() {
    let Some(core) = Core::paced("unlost-replaced", 0) else { return };
    let thread = core.conversation("Replaced", "First words");
    core.rests(thread);
    let mut window = core.window();
    window.click("Replaced");
    window.see("First words");
    window.gone("Stop");
    recall(&mut window, "First words");
    types(&mut window, " said better");
    window.key(Modifiers::NONE, Key::Enter);
    window.key(Modifiers::NONE, Key::Escape);
    types(&mut window, "For later");
    // An agent already at work on them is what Escape ends: they stand, with or without an answer.
    let start = Instant::now();
    loop {
        window.wait();
        let thread = to_value(core.does::<Get>(json!({ "threadId": thread })).read().unwrap()).unwrap();
        let messages = thread["messages"].as_array().unwrap().iter();
        let asked: Vec<_> = messages.filter(|one| one["role"] == "user").map(|one| &one["parts"][0]["text"]).collect();
        if asked == ["First words said better"] {
            break;
        }
        assert!(start.elapsed() < STUCK, "{asked:?}");
    }
    window.until("the new words", |window| window.query_all(said("First words said better")).next().is_some());
    holds(&mut window, "For later");
}

#[test]
fn a_text_that_is_set_aside_replaces_nothing_and_outlives_the_window() {
    let Some(core) = Core::paced("unlost-aside", 0) else { return };
    let thread = core.conversation("Set aside", "First words");
    core.rests(thread);
    let mut window = core.window();
    let stash = |window: &mut Window| window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    window.click("Set aside");
    window.see("First words");
    window.gone("Stop");
    recall(&mut window, "First words");
    types(&mut window, " and a long thought");
    stash(&mut window);
    holds(&mut window, "");
    window.see(ASIDE);
    window.gone(EDITS);
    // What is sent then is a message of its own.
    window.ask("Something else");
    assert_eq!(window.harness.query_all(said("First words")).count(), 2, "nothing was replaced");
    drop(window);

    let mut window = core.window();
    window.see("Something else");
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    stash(&mut window);
    holds(&mut window, "First words and a long thought");
    // The notice has the way back too, and goes with it.
    stash(&mut window);
    holds(&mut window, "");
    window.click("Take it back");
    holds(&mut window, "First words and a long thought");
    window.until("the end of the notice", |window| window.query_by_label_contains(ASIDE).is_none());
}

#[test]
fn a_picture_that_was_just_given_is_there_after_the_window_closes() {
    let Some(core) = Core::start("unlost-picture") else { return };
    core.conversation("Pictured", "Ready");
    image::RgbImage::from_pixel(900, 900, image::Rgb([90; 3])).save(core.folder.join("site/hinge.png")).unwrap();
    let mut window = core.window();
    window.click("Pictured");
    window.see("Ready");
    window.gone("Stop");
    types(&mut window, "Look at ");
    window.wait();
    throw(&mut window, &core, "hinge.png");
    window.leaves();
    let mut window = core.window();
    window.see("Remove hinge.png");
    holds(&mut window, "Look at [Image 1] ");
}

#[test]
fn what_is_written_beside_pictures_that_are_too_heavy_is_kept() {
    let Some(core) = Core::start("unlost-heavy") else { return };
    core.conversation("Heavy", "Ready");
    // Each may go, and not the three of them. What moves cannot be made lighter.
    let names = ["one.gif", "two.gif", "three.gif"];
    for (shade, name) in (0..).zip(names) {
        let file = core.folder.join("site").join(name);
        image::RgbImage::from_pixel(20, 20, image::Rgb([shade; 3])).save(&file).unwrap();
        OpenOptions::new().append(true).open(file).unwrap().write_all(&vec![0; 4 << 20]).unwrap();
    }
    let mut window = core.window();
    window.click("Heavy");
    window.see("Ready");
    window.gone("Stop");
    names.into_iter().for_each(|name| give(&mut window, &core, name));
    types(&mut window, "Read them");
    // Each picture came with its name.
    let whole = "[Image 1] [Image 2] [Image 3] Read them";
    holds(&mut window, whole);
    // The text is there before the last picture, and nothing goes without them all.
    let files = |record: serde_json::Value| record["value"]["input"]["attachments"].as_array().map_or(0, Vec::len);
    let start = Instant::now();
    while files(kept(&core, &mut window, whole)) < names.len() {
        assert!(start.elapsed() < STUCK, "not every picture went");
    }
    // It is no less there once the core said why it does not go.
    window.key(Modifiers::NONE, Key::Enter);
    window.see("the attachments weigh");
    holds(&mut window, whole);
    window.leaves();
    let mut window = core.window();
    names.into_iter().for_each(|name| window.see(&format!("Remove {name}")));
    holds(&mut window, whole);
}

#[test]
fn what_the_core_never_had_is_there_when_the_window_opens_again() {
    let Some(core) = Core::start("unlost-away") else { return };
    core.conversation("Far away", "Ready");
    let road = Road::of(&core);
    let mut window = core.window();
    window.click("Far away");
    window.see("Ready");
    window.gone("Stop");
    types(&mut window, "Begun");
    kept(&core, &mut window, "Begun");
    road.part();
    types(&mut window, " and a long thought");
    let file = core.folder.join("data/machines/home/unsent.json");
    window.until("the text on the disk", |_| file.exists());
    // Nothing tells this one that it goes.
    drop(window);

    road.join();
    let mut window = core.window();
    holds(&mut window, "Begun and a long thought");
    kept(&core, &mut window, "Begun and a long thought");
    window.until("the end of the file", |_| !file.exists());
}

#[test]
fn what_is_written_as_the_window_hides_is_kept() {
    let Some(core) = Core::start("unlost-hidden") else { return };
    core.conversation("Hidden", "Ready");
    let road = Road::of(&core);
    let mut window = core.window();
    window.click("Hidden");
    window.see("Ready");
    window.gone("Stop");
    types(&mut window, "Begun");
    let has = |record: &Record| record.value.as_ref().is_some_and(|value| value.input.text == "Begun");
    let records = || core.does::<List>(json!({})).read().unwrap();
    window.hides_until("the text in the core", || records().iter().any(has));
    // It is shown again, and the core is away as it hides once more.
    window.wait();
    road.part();
    types(&mut window, " and a long thought");
    let file = core.folder.join("data/machines/home/unsent.json");
    window.hides_until("the text on the disk", || file.exists());
}

#[cfg(unix)]
#[test]
fn what_a_core_that_stands_still_was_given_is_there_when_the_window_opens_again() {
    let Some(core) = Core::start("unlost-still") else { return };
    core.conversation("Still", "Ready");
    let mut window = core.window();
    window.click("Still");
    window.see("Ready");
    window.gone("Stop");
    types(&mut window, "Begun");
    kept(&core, &mut window, "Begun");
    super::voice::holds(&core, "-STOP");
    types(&mut window, " and a long thought");
    let file = core.folder.join("data/machines/home/unsent.json");
    window.until("the text on the disk", |_| file.exists());
    drop(window);
    super::voice::holds(&core, "-CONT");
    let mut window = core.window();
    holds(&mut window, "Begun and a long thought");
    kept(&core, &mut window, "Begun and a long thought");
    window.until("the end of the file", |_| !file.exists());
}

#[test]
fn a_conversation_that_could_not_begin_keeps_what_it_was_to_begin_with() {
    let Some(core) = Core::among("unlost-worktree", 0, commands::repository) else { return };
    let path = core.folder.join("site").display().to_string();
    core.does::<Add>(json!({ "path": path }));
    let mut window = core.window();
    window.see("Project: site");
    window.click("Add to the message");
    window.take(Role::CheckBox, "Worktree");
    window.key(Modifiers::NONE, Key::Escape);
    let (git, away) = (core.folder.join("site/.git"), core.folder.join("away"));
    fs::rename(&git, &away).unwrap();
    window.write("Begin apart");
    window.see("Error");
    holds(&mut window, "Begin apart");
    fs::rename(away, git).unwrap();
    window.write("");
    let apart = |thread: &Thread| thread.branch.is_some() && thread.cwd.contains("worktree");
    window.until("the conversation in its worktree", |_| core.threads().iter().any(apart));
}

#[test]
fn a_draft_that_another_device_moves_stays_in_view() {
    moves("unlost-moved", true);
}

#[test]
fn the_first_draft_of_a_project_moves_too() {
    moves("unlost-first", false);
}

fn moves(name: &str, another: bool) {
    let Some(core) = Core::paced(name, 0) else { return };
    core.conversation("Sent before", "First");
    fs::create_dir(core.folder.join("other")).unwrap();
    core.does::<Add>(json!({ "path": core.folder.join("other").display().to_string() }));
    let site = core.threads().remove(0).project_id;
    let mut window = core.window();
    window.click("Project: site");
    window.click("other");
    window.see("Project: other");
    window.at_the_box();
    if another {
        types(&mut window, "One");
        window.click("New conversation");
        holds(&mut window, "");
    }
    types(&mut window, "Moved words");
    let mut record = kept(&core, &mut window, "Moved words");
    record["expectedRevision"] = record["revision"].clone();
    record["value"]["draft"]["projectId"] = json!(site);
    assert!(core.does::<Put>(record).accepted);
    window.see("Project: site");
    holds(&mut window, "Moved words");
    types(&mut window, " too");
    kept(&core, &mut window, "Moved words too");
    assert_eq!(window.harness.query_all_by_label("One").next().is_some(), another, "the first one is where it was");
}

#[test]
fn a_message_goes_behind_the_summary_wherever_the_person_went() {
    let Some(core) = Core::paced("unlost-cold", 0) else { return };
    let long = "/cached 1 5000\n/context 90000\nLong words";
    let threads = ["The first", "The second"].map(|title| core.conversation(title, long));
    threads.into_iter().for_each(|thread| core.rests(thread));
    let mut window = core.window();
    window.click("The first");
    window.see("Long words");
    window.gone("Stop");
    window.wait();
    window.write("Go on");
    window.see("before sending?");
    // The answer comes once the person is elsewhere.
    #[cfg(unix)]
    super::voice::holds(&core, "-STOP");
    window.click("Compact, then send");
    window.key(Modifiers::COMMAND, Key::N);
    window.gone("Long words");
    #[cfg(unix)]
    super::voice::holds(&core, "-CONT");
    window.click("The second");
    window.see("Long words");
    window.write("This one waits");
    window.see("before sending?");
    window.click("Cancel");
    holds(&mut window, "This one waits");
    window.click("The first");
    window.until("the message and its answer", |window| window.query_all(said("Go on")).count() == 2);
    holds(&mut window, "");
}

#[test]
fn the_files_offered_are_those_of_the_project() {
    let Some(core) = Core::paced("unlost-files", 0) else { return };
    for name in ["site", "other"] {
        let folder = core.folder.join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("only-{name}.txt")), "").unwrap();
        core.does::<Add>(json!({ "path": folder.display().to_string() }));
    }
    let mut window = core.window();
    window.see("Project: other");
    types(&mut window, "@");
    window.see("only-other.txt");
    window.key(Modifiers::NONE, Key::Escape);
    window.click("Project: other");
    window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.get_by_role(Role::TextInput).type_text("site");
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Project: site");
    erase(&mut window);
    types(&mut window, "@");
    window.see("only-site.txt");
    assert!(window.harness.query_by_label_contains("only-other.txt").is_none());
}

#[test]
fn conclusions_wait_for_the_person_to_come_back() {
    let Some(core) = Core::paced("unlost-forks", 0) else { return };
    let id = core.conversation("The source", "Hello");
    core.rests(id);
    let open = core.does::<Get>(json!({ "threadId": id })).read().unwrap();
    let message = open.shown.messages.last().unwrap().read().unwrap().head.id;
    for title in ["One branch", "Another branch"] {
        core.does::<Fork>(json!({ "threadId": id, "messageId": message }));
        let all = core.threads();
        let fork = all.iter().find(|thread| thread.fork_origin.is_some() && !thread.title.ends_with("branch")).unwrap();
        core.does::<Update>(json!({ "threadId": fork.id, "title": title }));
    }
    let mut window = core.window();
    window.click("One branch");
    window.see("Forked from");
    window.click("Send conclusions back");
    window.harness.event(egui::Event::Text("It works with less flour".into()));
    window.harness.step();
    window.see("24/4000");
    window.click("Another branch");
    window.gone("24/4000");
    window.click("One branch");
    window.see("24/4000");
}

#[test]
fn a_task_that_is_not_added_outlives_the_window() {
    let Some(core) = Core::paced("unlost-task", 0) else { return };
    let id = core.conversation("The shed", "Hello");
    core.rests(id);
    let field = || kittest::By::new().role(Role::TextInput).label("Add a todo");
    let open = |first: bool| {
        let mut window = core.window();
        // The next windows open there, with the panel as it was.
        if first {
            window.click("The shed");
            window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::K);
        }
        window.until("the field", |window| window.query(field()).is_some());
        window.harness.step();
        window
    };
    let mut window = open(true);
    window.harness.get(field()).focus();
    window.harness.step();
    window.harness.get(field()).type_text("Oil the hinge");
    window.harness.step();
    window.leaves();
    let mut window = open(false);
    window.until("what was written", |window| window.get(field()).value().as_deref() == Some("Oil the hinge"));
    // Nothing of it is left once it is added.
    window.harness.get(field()).focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("an empty field", |window| window.get(field()).value().is_none_or(|text| text.is_empty()));
    window.see("Oil the hinge");
    window.leaves();
    let window = open(false);
    assert!(window.harness.get(field()).value().is_none_or(|text| text.is_empty()));
}
