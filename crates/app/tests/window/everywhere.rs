//! What a person looks for on every machine at once, and what goes from one to another.

use super::{
    Core, Window,
    composer::{give, send_with},
    unlost::types,
};
use app::App;
use egui::{Event, Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::{Map, Value, json};
use std::fs;

fn pair(name: &str) -> Option<(Core, Core)> {
    let (core, other) = (Core::paced(name, 0)?, Core::paced(&format!("{name}-other"), 0)?);
    core.joins(&other);
    core.calls(&other, "Attic");
    Some((core, other))
}

fn written(window: &Window) -> String {
    let field = window.harness.query_by_role(Role::MultilineTextInput);
    field.and_then(|field| field.value()).unwrap_or_default()
}

/// Whether a line of the search has this title, and says that.
fn says(window: &Harness<App>, title: &str, about: &str) -> bool {
    let lines = window.query_all_by_role_and_label(Role::Button, title);
    lines.into_iter().any(|line| line.accesskit_node().description().is_some_and(|said| said.contains(about)))
}

#[test]
fn the_search_finds_what_is_on_every_machine() {
    let Some((core, mut other)) = pair("sought-all") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    other.rests(other.conversation("There", "A heron stood by the pond"));
    other.quiet("Cellar", 1);
    let mut window = core.window();
    window.see("Here");
    window.see("There");
    // By its name, by the name of its machine, and by what was said in it.
    window.seek("ther");
    window.until("the conversation, with its machine", |window| says(window, "There", "Attic"));
    window.key(Modifiers::NONE, Key::Escape);
    window.seek("heron");
    window.until("what was said there", |window| says(window, "There", "A heron stood"));
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the end of the search", |window| window.query_by_role(Role::TextInput).is_none());
    window.see("A heron stood by the pond");
    // Its projects, each with its conversations.
    window.click("Here");
    window.see("Hello from here");
    window.seek("cellar");
    // What has this very name comes first, before the conversations that are in it.
    window.until("the project", |window| window.query_all_by_role_and_label(Role::Button, "Cellar").count() > 1);
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Back to results");
    window.until("the one conversation of the project", |window| {
        window.query_all_by_role_and_label(Role::Button, "Cellar 0").next().is_some()
    });
    window.key(Modifiers::NONE, Key::Escape);
    window.key(Modifiers::NONE, Key::Escape);
    // One that is away is named, and the rest is there.
    other.stop();
    window.see("Attic is offline");
    window.seek("hello");
    window.see("Messages and attachments not searched on Attic.");
    window.until("what was said here", |window| says(window, "Here", "Hello from here"));
}

#[test]
fn a_new_conversation_goes_to_a_project_of_another_machine() {
    let Some((core, other)) = pair("handed") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    other.quiet("Cellar", 0);
    fs::write(core.folder.join("site/notes.md"), "# Notes").unwrap();
    let mut window = core.window();
    // One without a conversation is folded, unless the new one would go there.
    window.until("the other machine", |window| {
        ["Cellar", "No conversations"].iter().any(|name| window.query_all_by_label_contains(name).next().is_some())
    });
    window.click("New conversation");
    window.see("Project: site");
    types(&mut window, "Look at this");
    give(&mut window, &core, "notes.md");
    window.click("Project: site");
    window.until("the machines", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.run_steps(2);
    window.harness.get_by_role(Role::TextInput).type_text("attic cellar");
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Project: Cellar");
    window.see("Remove notes.md");
    assert_eq!(written(&window), "Look at this");
    send_with(&mut window, "notes.md");
    window.until("the conversation there", |_| other.threads().len() == 1);
    window.see("notes.md");
    assert_eq!(core.threads().len(), 1);
    // Nothing of it is left where it was begun.
    window.click("Here");
    window.see("Hello from here");
    window.click("New conversation");
    window.see("Project: site");
    assert_eq!(written(&window), "");
}

#[test]
fn the_best_answer_of_all_machines_is_the_first_project() {
    let Some((core, other)) = pair("best") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    core.quiet("Wine cellar", 0);
    other.rests(other.conversation("There", "Hello from there"));
    other.quiet("Cellar", 0);
    let mut window = core.window();
    window.see("There");
    window.see("Project: site");
    types(&mut window, "Look at this");
    window.key(Modifiers::COMMAND, Key::F);
    window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.run_steps(2);
    window.harness.event(Event::Text("cellar".into()));
    window.harness.step();
    assert!(says(&window.harness, "Cellar", "Attic"), "it says which machine each is on");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Project: Cellar");
    window.until("what was written, there", |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.and_then(|field| field.value()).as_deref() == Some("Look at this")
    });
}

#[test]
fn a_conversation_of_another_machine_is_named_with_it() {
    let Some((core, other)) = pair("named") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let there = other.conversation("There", "Hello from there");
    other.rests(there);
    let id = other.call::<api::group::Get>(json!({})).unwrap().own;
    let mut window = core.window();
    window.click("Here");
    window.see("Hello from here");
    window.menu("There");
    window.until("the line of its menu", |window| {
        let lines = window.query_all_by_role_and_label(Role::Button, "Add to the message");
        lines.into_iter().any(|line| line.rect().width() > 60.0)
    });
    window.hit("the line of its menu", |window| {
        let mut lines = window.query_all_by_role_and_label(Role::Button, "Add to the message").map(|line| line.rect());
        lines.find(|line| line.width() > 60.0)
    });
    window.until("its name in the box", |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.and_then(|field| field.value()).is_some_and(|text| text.contains("@"))
    });
    assert_eq!(written(&window), format!("@{id}/{there} (There) "));
}

#[test]
fn what_waited_for_a_machine_is_placed_when_it_answers() {
    let Some((core, mut other)) = pair("waited-far") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    let there = other.conversation("There", "Hello from there");
    other.rests(there);
    let id = other.call::<api::group::Get>(json!({})).unwrap().own;
    let project = other.threads()[0].project_id;
    let url = "https://attic.example";
    let of = json!([url, "attic", "/srv/boite"]);
    let panel = json!({ "isOpen": true, "activeSurfaceId": "files", "surfaces": [{ "id": "files", "kind": "files" }] });
    let waits = [
        ("boite.envs".into(), json!([{ "url": url, "label": "Attic", "coreId": id }])),
        ("boite.updates-later".into(), json!([format!("{url}/boite@99.0.0")])),
        (format!("boite.foldedProjects.v1:{of}"), json!([project])),
        (
            format!("boite.unsent.v1:{of}:entry:{}", json!(["inputs", there])),
            json!({ "updatedAt": 9, "value": { "text": "Half a sentence", "editing": null, "attachments": [], "queued": [] } }),
        ),
        ("boite:composer-stash:v1".into(), json!({ json!([url, there]).to_string(): "Put aside" })),
        ("boite:right-panel:v1".into(), json!({ "version": 1, "threads": { json!([url, there]).to_string(): panel } })),
    ];
    let waits: Map<String, Value> =
        waits.into_iter().map(|(key, text): (String, Value)| (key, text.to_string().into())).collect();
    let file = core.folder.join("data/window-carried.json");
    fs::write(&file, Value::Object(waits.clone()).to_string()).unwrap();
    let left = || serde_json::from_slice::<Map<String, Value>>(&fs::read(&file).unwrap()).unwrap();

    // While it is away nothing is lost.
    other.stop();
    let mut window = core.window();
    window.click("Here");
    window.see("Hello from here");
    window.see("Here");
    window.wait();
    assert_eq!(left(), waits);
    other.returns();
    window.until("all of it placed", |_| left().len() == 1);
    let kept = core.keeps(|kept| kept["folded"] == json!([project]));
    assert_eq!(kept["put_off"], json!([format!("{id}/boite@99.0.0")]));
    assert_eq!(kept["panel"]["of"][0][0], json!(there));
    let aside = fs::read_to_string(core.folder.join("data/machines").join(&id).join("window-aside.json")).unwrap();
    assert!(aside.contains("Put aside"));
    drop(window);
    let mut window = core.window();
    window.see("Attic");
    window.seek("There");
    window.until("the conversation there", |window| says(window, "There", "Attic"));
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Hello from there");
    window.until("the words in the box", |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.and_then(|field| field.value()).as_deref() == Some("Half a sentence")
    });
}

#[test]
fn the_machines_that_a_link_alone_reached_are_named_with_the_way_back() {
    let Some((core, other)) = pair("linked-alone") else { return };
    core.conversation("Here", "Hello from here");
    let id = other.call::<api::group::Get>(json!({})).unwrap().own;
    let machines = json!([
        { "url": "https://attic.example", "label": "Attic", "coreId": id, "token": "of-nobody" },
        { "url": "https://shed.example", "label": "Shed", "token": "of-nobody" },
    ]);
    let choices = json!({
        "boite.locale": "en",
        "boite.onboarding": json!({ "version": 2, "at": 1 }).to_string(),
        "boite.telemetryAsk": "later",
        "boite.envs": machines.to_string(),
    });
    let data = core.folder.join("data");
    fs::write(data.join("app-choices.json"), json!({ "version": 1, "choices": choices }).to_string()).unwrap();
    fs::remove_file(data.join("window.json")).unwrap();
    let mut window = core.window();
    window.see("Here");
    window.page("Machines and updates");
    window.see("Not in the group");
    window.see("https://shed.example");
    window.see("To bring one back, add a device below");
    // The one that is in the group is there, and not among the others.
    let kept = core.keeps(|kept| kept["unlisted"].as_array().is_some_and(|all| all.len() == 1));
    assert_eq!(kept["unlisted"][0]["name"], "Shed");
    assert!(!kept.to_string().contains("of-nobody"));
    window.reach("Remove machine");
    window.reach("Confirm: Remove machine");
    window.gone("https://shed.example");
    window.gone("Not in the group");
    core.keeps(|kept| kept["unlisted"] == json!([]));
}

#[test]
fn a_person_sees_what_was_spent_on_every_machine_or_on_one() {
    let Some((core, mut other)) = pair("spent") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    for nth in 0..2 {
        other.rests(other.conversation(&format!("There {nth}"), "Hello from there"));
    }
    let mut window = core.window();
    window.see("There 1");
    window.page("Usage");
    window.part("Turns");
    window.see("3 turns in 30 days");
    window.press("Machine: ");
    window.take(Role::CheckBox, "Attic");
    window.see("2 turns in 30 days");
    window.press("Machine: Attic");
    window.take(Role::CheckBox, "All machines");
    window.see("3 turns in 30 days");
    // The sum says what it lacks.
    other.stop();
    window.see("Not counted, not connected: Attic");
    window.see("1 turn in 30 days");
    // The agents of each are on one page too.
    window.reach("Task manager");
    let away = |window: &Harness<App>| window.query_all_by_label("Switched off or out of reach").count();
    window.until("the one that is away", |window| away(window) == 1);
    window.see("1 of 2 machines online");
    window.reach("Show the agents on Attic");
    window.see("Machine disconnected");
}

#[test]
fn an_incident_of_another_machine_is_taken_there() {
    let Some((core, other)) = pair("broken") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    other.rests(other.conversation("There", "Hello from there"));
    for one in [&core, &other] {
        one.call::<api::settings::Set>(json!({ "incidents": true }));
    }
    other.report("The roof leaks", api::incidents::Priority::P1);
    let mut window = core.window();
    window.see("There");
    window.click("Incidents");
    window.press("The roof leaks");
    window.click("Take it");
    window.see("Let it go");
    assert_eq!(other.incidents()[0].status, api::incidents::IncidentStatus::InProgress);
    assert!(core.incidents().is_empty());
}

#[test]
fn a_new_mochi_lives_on_the_machine_that_is_chosen() {
    let Some((core, other)) = pair("hatched") else { return };
    core.rests(core.conversation("Here", "Hello from here"));
    other.rests(other.conversation("There", "Hello from there"));
    let mut window = core.window();
    window.see("There");
    window.click("New mochi");
    window.see("Engine settings");
    window.press("New mochi");
    window.fill("Name", "Mira");
    let own = window.harness.get_by_label_contains("Machine: ").accesskit_node().label().unwrap();
    window.reach(&own);
    window.take(Role::CheckBox, "Attic");
    window.until("the machine", |window| window.query_by_label("Machine: Attic").is_some());
    window.reach("Create");
    window.see("Mira's settings");
    let named = |core: &Core| {
        let all = core.call::<api::mochis::Get>(json!({})).profiles;
        all.iter().any(|mochi| mochi.own.name == "Mira")
    };
    assert!(named(&other) && !named(&core));
}

#[test]
fn a_folder_of_another_machine_becomes_a_project_there() {
    let Some((core, other)) = pair("folder") else { return };
    other.rests(other.conversation("There", "Hello from there"));
    fs::create_dir_all(other.folder.join("house/garden")).unwrap();
    let mut window = core.window();
    window.see("There");
    window.see("Project: Drafts");
    types(&mut window, "What is in there?");
    window.click("Work in a folder of mine");
    window.see("Choose this folder");
    window.press("Machine: ");
    window.take(Role::CheckBox, "Attic");
    window.see("Machine: Attic");
    window.fits(&["Folder above", "house", "Machine: Attic", "Choose this folder", "Cancel"]);
    window.click("house");
    window.click("garden");
    window.gone("garden");
    window.click("Choose this folder");
    window.see("Project: garden");
    // What was written for no project comes along.
    window.until("the words there", |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.and_then(|field| field.value()).as_deref() == Some("What is in there?")
    });
    let has = |core: &Core| {
        let all = core.call::<api::projects::List>(json!({}));
        all.iter().any(|project| project.name == "garden")
    };
    assert!(has(&other) && !has(&core));
}
