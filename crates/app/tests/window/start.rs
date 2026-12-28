//! Where the window opens: on the machine, and on the conversation or the page, that it was last on.

use super::{Core, Window};
use api::{
    projects::Add,
    threads::{Remove, ThreadParams},
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::atomic::Ordering::Relaxed};

impl Window<'_> {
    /// Goes to a conversation, and leaves the window once that is written down.
    fn leaves_on(mut self, core: &Core, title: &str, said: &str) {
        self.click(title);
        self.see(said);
        core.keeps(|kept| kept["last"]["on"]["thread"].is_string());
    }

    fn is_said(&self, text: &str) -> bool {
        self.harness.query_all_by_label_contains(text).next().is_some()
    }
}

/// Where this computer keeps the list of the other one.
fn copy(core: &Core, other: &Core) -> PathBuf {
    let id = other.call::<api::group::Get>(json!({})).unwrap().own;
    core.folder.join("data/machines").join(&*id).join("list.json")
}

fn pair(name: &str) -> Option<(Core, Core)> {
    let (core, other) = (Core::paced(name, 0)?, Core::paced(&format!("{name}-other"), 0)?);
    core.joins(&other);
    core.calls(&other, "Attic");
    core.rests(core.conversation("Here", "Hello from here"));
    other.rests(other.conversation("There", "Hello from there"));
    Some((core, other))
}

#[test]
fn the_window_opens_where_it_was_on_another_machine() {
    let Some((core, other)) = pair("start") else { return };
    core.window().leaves_on(&core, "There", "Hello from there");
    let mut window = core.window();
    window.see("Hello from there");
    window.ask("And this goes there");
    window.until("the words there", |_| other.threads().iter().any(|thread| thread.title == "There"));
    // A page too, which is left for a new conversation.
    window.page("Appearance");
    core.keeps(|kept| kept["last"]["on"]["settings"] == "appearance");
    drop(window);
    let mut window = core.window();
    window.see("Interface size");
    window.key(Modifiers::NONE, Key::Escape);
    window.until("a box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
}

#[test]
fn a_new_conversation_starts_in_the_project_that_the_person_was_in() {
    let Some(core) = Core::paced("start-project", 0) else { return };
    let thread = core.conversation("Here", "Hello from here");
    core.rests(thread);
    let barn = core.folder.join("barn");
    fs::create_dir(&barn).unwrap();
    let barn = core.does::<Add>(json!({ "path": barn })).id;
    // They were in none yet: it is where something was said last, and not the newest one.
    let mut window = core.window();
    window.see("Project: site");
    window.click("Project: site");
    window.click("barn");
    window.see("Project: barn");
    core.keeps(|kept| kept["latest"].as_object().is_some_and(|all| all.values().eq([&json!(barn)])));
    drop(window);
    core.says(thread, "Something more, from an agent");
    let mut window = core.window();
    window.see("Project: barn");
    window.click("Here");
    window.see("Something more");
    core.keeps(|kept| kept["latest"].as_object().is_some_and(|all| !all.values().eq([&json!(barn)])));
}

#[test]
fn a_conversation_that_is_gone_is_left_for_a_new_one() {
    let Some((core, other)) = pair("start-gone") else { return };
    core.window().leaves_on(&core, "There", "Hello from there");
    let thread_id = other.threads()[0].id;
    other.runtime.block_on(other.client.call::<Remove>(&ThreadParams { thread_id })).unwrap();
    let mut window = core.window();
    window.see("Start a conversation");
    window.wait();
    assert!(!window.is_said("not found") && !window.is_said("Hello from"));
}

#[test]
fn a_machine_that_does_not_answer_gives_way_to_one_that_does() {
    let Some((core, mut other)) = pair("start-off") else { return };
    let copy = copy(&core, &other);
    let mut window = core.window();
    window.until("its list on this computer", |_| copy.exists());
    window.leaves_on(&core, "There", "Hello from there");
    other.stop();
    let mut window = core.window();
    window.see("Attic is offline");
    // Nobody did anything: the window is on this computer after a while.
    window.see("Start a conversation");
    window.until("no word of the other over the page", |window| {
        window.query_all_by_label_contains("copy as of").next().is_none()
    });
    // The list says that it is away, and nothing else does.
    assert!(!window.is_said("connection to Boite"));
    window.click("Here");
    window.ask("Still here");
}

#[test]
fn the_list_of_a_machine_that_is_off_is_there_as_it_was() {
    let Some((core, mut other)) = pair("start-copy") else { return };
    let door = core.guarded();
    let copy = copy(&core, &other);
    let mut window = core.window();
    window.see("There");
    window.until("its list on this computer", |_| copy.exists());
    drop(window);
    other.stop();
    let mut window = core.window();
    window.click("There");
    window.see("Attic is offline: copy as of");
    other.returns();
    window.see("Hello from there");
    window.ask("And it goes on");
    // Once it lets this computer in no more, nothing it said stays here.
    door.is_shut.store(true, Relaxed);
    other.sends_all_away();
    window.see("Attic no longer lets this computer in");
    window.until("the end of the copy", |_| !copy.exists());
}

#[test]
fn the_machine_that_the_app_before_was_on_is_the_first_one() {
    let Some((core, other)) = pair("start-app") else { return };
    let id = other.call::<api::group::Get>(json!({})).unwrap().own;
    let data = core.folder.join("data");
    let waits = json!({
        "boite.core": json!({ "url": "https://attic.example", "token": "of-nobody", "coreId": id }).to_string(),
        "boite.envs": json!([{ "url": "https://attic.example", "label": "Attic", "coreId": id }]).to_string(),
    });
    fs::write(data.join("window-carried.json"), waits.to_string()).unwrap();
    let mut window = core.window();
    window.see("Start a conversation");
    window.wait();
    core.keeps(|kept| kept["last"]["machine"]["core"] == *id);
    drop(window);
    let left: Value = serde_json::from_slice(&fs::read(data.join("window-carried.json")).unwrap()).unwrap();
    assert!(left.get("boite.core").is_none() && left.get("boite.envs").is_some());
}
