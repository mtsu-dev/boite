//! Conversations that are not sent yet: of no project, that leave no trace, and several at once.

use super::{
    Core, Window,
    composer::{send_with, throw},
    kept::Road,
    unlost::types,
};
use api::{
    composer::{ListPage, PageParams, Put, PutParams},
    projects::{List, ProjectKind},
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, NodeT, Queryable};
use rusqlite::Connection;
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant},
};

fn written(window: &Window) -> String {
    window.harness.query_by_role(Role::MultilineTextInput).and_then(|field| field.value()).unwrap_or_default()
}

fn holds(window: &mut Window, text: &str) {
    window.until(&format!("the box with {text:?}"), |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.is_some_and(|field| field.value().unwrap_or_default() == text)
    });
}

/// All that the core keeps of what is written.
fn records(core: &Core) -> String {
    let page = core.runtime.block_on(core.client.call::<ListPage>(&PageParams::default())).unwrap();
    serde_json::to_string(&page).unwrap()
}

#[test]
fn a_conversation_begins_without_a_project() {
    let Some(core) = Core::paced("no-project", 0) else { return };
    let mut window = core.window();
    window.see("Project: Drafts");
    window.see("Work in a folder of mine");
    window.ask("Hello from nowhere");
    let projects = core.runtime.block_on(core.client.call::<List>(&api::Empty {})).unwrap();
    assert_eq!(projects.iter().map(|project| project.kind).collect::<Vec<_>>(), [Some(ProjectKind::Drafts)]);
    // The next one begins there too.
    window.click("New conversation");
    window.see("Project: Drafts");
}

#[test]
fn an_incognito_conversation_goes_once_it_is_left() {
    let Some(core) = Core::paced("incognito", 0) else { return };
    core.conversation("The other one", "Ordinary");
    let mut window = core.window();
    window.click("Project: site");
    window.click("Drafts");
    window.see("Project: Drafts");
    window.at_the_box();
    window.harness.get_by_role(Role::MultilineTextInput).type_text("A secret of mine");
    window.harness.step();
    // What was written goes along, there and back.
    window.click("Incognito");
    window.see("are erased when you leave it");
    holds(&mut window, "A secret of mine");
    window.wait();
    assert!(!records(&core).contains("A secret of mine"), "the core has no trace of it");
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the question and its answer", |window| {
        window.query_all_by_label_contains("A secret of mine").count() >= 2
    });
    window.gone("Stop");
    window.see("Incognito: this conversation");
    assert!(core.threads().iter().any(|thread| thread.incognito));
    window.click("The other one");
    window.see("Ordinary");
    window.until("the end of it", |_| core.threads().iter().all(|thread| !thread.incognito));
    assert!(!records(&core).contains("A secret of mine"));
    // There is no way back to it.
    window.key(Modifiers::ALT, Key::ArrowLeft);
    window.see("Project: ");
    assert_eq!(written(&window), "");
}

#[test]
fn a_project_has_several_conversations_that_are_not_sent() {
    let Some(core) = Core::paced("several", 0) else { return };
    core.conversation("Sent before", "First");
    let mut window = core.window();
    window.see("Project: site");
    for text in ["Write the tests", "Then the manual"] {
        window.harness.get_by_role(Role::MultilineTextInput).type_text(text);
        window.harness.step();
        window.click("New conversation");
        holds(&mut window, "");
    }
    window.click("Write the tests");
    holds(&mut window, "Write the tests");
    window.wait();
    drop(window);

    // They are there the next time, each with its words, and one goes without the other.
    let mut window = core.window();
    window.click("Then the manual");
    holds(&mut window, "Then the manual");
    window.key(Modifiers::NONE, Key::Enter);
    let said = || By::new().role(Role::Label).label_contains("Then the manual");
    window.until("the question and its answer", |window| window.query_all(said()).count() == 2);
    window.harness.get_by_role_and_label(Role::Button, "Write the tests").focus();
    window.harness.step();
    window.key(Modifiers::SHIFT, Key::F10);
    window.click("Delete draft");
    window.gone("Write the tests");
    window.wait();
    let kept = records(&core);
    assert!(!kept.contains("Write the tests") && !kept.contains("Then the manual"), "{kept}");
}

/// With its file, it waits for the machine that is away. The page that shows it goes on with what it became.
#[test]
fn one_that_is_sent_while_the_core_is_away_begins_once_that_is_back() {
    let Some(core) = Core::paced("begun-away", 0) else { return };
    core.conversation("Sent before", "First");
    fs::write(core.folder.join("site/plan.txt"), "The plan").unwrap();
    let road = Road::of(&core);
    let mut window = core.window();
    window.see("Project: site");
    // What it begins with is known.
    window.see("Model: Echo");
    road.part();
    window.see("Looking for Boite");
    throw(&mut window, &core, "plan.txt");
    window.see("Remove plan.txt");
    types(&mut window, "Begin with this");
    send_with(&mut window, "plan.txt");
    window.click("Begin with this");
    window.see("Edit this waiting message: Begin with this");
    types(&mut window, "And then this");
    road.join();
    let said = || By::new().role(Role::Label).label_contains("Begin with this");
    window.until("the question and its answer", |window| window.query_all(said()).count() == 2);
    let begun: Vec<_> = core.threads().into_iter().filter(|thread| thread.title.contains("Begin with this")).collect();
    assert_eq!(begun.len(), 1, "it begins once");
    window.see("plan.txt");
    holds(&mut window, "And then this");
}

/// What was written since stayed in the draft, and the conversation that was opened meanwhile said that its connection
/// was closed.
#[test]
fn one_that_begins_while_another_is_on_screen_keeps_what_was_written_since() {
    let Some(core) = Core::paced("begun-elsewhere", 0) else { return };
    core.conversation("Sent before", "First");
    let road = Road::of(&core);
    let mut window = core.window();
    window.see("Project: site");
    // What it begins with is known.
    window.see("Model: Echo");
    road.part();
    window.see("Looking for Boite");
    types(&mut window, "Begin with this");
    window.key(Modifiers::NONE, Key::Enter);
    window.click("Begin with this");
    window.see("Edit this waiting message: Begin with this");
    types(&mut window, "And then this");
    window.click("Sent before");
    window.wait();
    assert!(window.harness.query_by_label_contains("is closed").is_none());
    road.join();
    let begun = || core.threads().into_iter().find(|thread| thread.title.contains("Begin with this"));
    window.until("the conversation", |_| begun().is_some());
    core.rests(begun().unwrap().id);
    // The agent may name it at any time.
    window.press("Begin with this");
    holds(&mut window, "And then this");
    assert!(window.harness.query_by_label_contains("is closed").is_none());
}

/// The core of this computer is no other machine, whose files were the only ones kept here.
#[test]
fn a_file_that_waits_for_the_core_is_there_after_the_window_closes() {
    let Some(core) = Core::paced("kept-away", 0) else { return };
    core.conversation("Sent before", "First");
    fs::write(core.folder.join("site/plan.txt"), "The plan").unwrap();
    let road = Road::of(&core);
    let mut window = core.window();
    window.see("Project: site");
    road.part();
    window.see("Looking for Boite");
    throw(&mut window, &core, "plan.txt");
    window.see("Remove plan.txt");
    window.leaves();
    road.join();
    let mut window = core.window();
    window.see("Remove plan.txt");
}

/// It was asked for the files at once, and said that its connection was closed.
#[test]
fn a_file_named_while_the_core_is_away_is_looked_for_once_that_is_back() {
    let Some(core) = Core::paced("named-away", 0) else { return };
    core.conversation("Sent before", "First");
    fs::write(core.folder.join("site/plan.txt"), "The plan").unwrap();
    let road = Road::of(&core);
    let mut window = core.window();
    window.see("Project: site");
    road.part();
    window.see("Looking for Boite");
    types(&mut window, "Look at @pla");
    window.wait();
    assert!(window.harness.query_by_label_contains("is closed").is_none());
    // Nor does the search, which looks among those that were put away too.
    window.click("Search");
    window.wait();
    assert!(window.harness.query_by_label_contains("is closed").is_none());
    window.key(Modifiers::NONE, Key::Escape);
    road.join();
    window.see("plan.txt");
    assert!(window.harness.query_by_label_contains("is closed").is_none());
}

/// It waited there for the connection to be lost, which it was not.
#[test]
fn what_a_busy_core_refuses_goes_once_it_is_not() {
    let Some(core) = Core::paced("busy", 0) else { return };
    let thread = core.conversation("Bake", "Bread");
    core.rests(thread);
    let mut window = core.window();
    window.click("Bake");
    window.see("Bread");
    window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    let holder = Connection::open(core.folder.join("data/boite.db")).unwrap();
    holder.busy_timeout(Duration::from_secs(5)).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    window.write("And butter");
    // The core refuses it after fifteen seconds at most: ten to come to it, and five for the journal.
    let refused = Instant::now() + Duration::from_secs(16);
    while Instant::now() < refused {
        window.wait();
    }
    drop(holder);
    let said = || By::new().role(Role::Label).label_contains("And butter");
    window.until("the question and its answer", |window| window.query_all(said()).count() == 2);
}

/// One that was sent from another device, with an agent nobody chose. It cannot begin.
fn stuck(core: &Core) {
    core.conversation("Sent before", "First");
    let project = core.threads()[0].project_id;
    let params: PutParams = serde_json::from_value(json!({
        "section": "drafts", "id": "0b9c2b1e-6f0a-4a53-9d5e-1f2f6d3c7a11", "expectedRevision": 0,
        "value": {
            "input": { "text": "", "attachments": [], "paused": false,
                "queued": [{ "id": "msg_00000000000000000001", "text": "Begin without me", "attachments": [] }] },
            "draft": { "projectId": project, "worktree": false }, "choice": null,
        },
    }))
    .unwrap();
    assert!(core.runtime.block_on(core.client.call::<Put>(&params)).unwrap().accepted);
}

#[test]
fn one_that_could_not_begin_says_why() {
    let Some(core) = Core::paced("failed", 0) else { return };
    stuck(&core);
    let mut window = core.window();
    window.until("why it did not begin", |window| {
        let row = window.query_by_role_and_label(Role::Button, "Begin without me");
        row.is_some_and(|row| row.accesskit_node().description().is_some_and(|said| said.contains("Not started: ")))
    });
    window.click("Begin without me");
    window.see("Edit this waiting message: Begin without me");
    window.harness.get_by_role_and_label(Role::Button, "Begin without me").focus();
    window.harness.step();
    window.key(Modifiers::SHIFT, Key::F10);
    window.click("Cancel the start");
    holds(&mut window, "Begin without me");
}

/// What is sent there next goes with it, and is no conversation of its own.
#[test]
fn one_that_could_not_begin_goes_with_what_is_sent_next() {
    let Some(core) = Core::paced("failed-next", 0) else { return };
    stuck(&core);
    let mut window = core.window();
    window.click("Begin without me");
    window.see("Edit this waiting message: Begin without me");
    window.write("And this");
    for text in ["Begin without me", "And this"] {
        let said = || By::new().role(Role::Label).label_contains(text);
        window.until(&format!("{text:?} and its answer"), |window| window.query_all(said()).count() >= 2);
    }
    assert_eq!(core.threads().len(), 2, "one conversation holds both");
}
