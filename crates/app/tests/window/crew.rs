//! What a person does with the subagents and the workflows of a conversation, in the panel beside it.

use super::{Core, Window, counts::draws, program, speed::left_alone};
use api::{
    council,
    letters::Mode,
    talk::{self, Config},
    todos, workflows,
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;
use std::{fs, path::Path, time::Duration};

const SPAWNS: &str = "/run boite delegate spawn /ask now? --title Station\nIt counts";

/// The surface of the subagents, beside this conversation.
fn beside<'a>(core: &'a Core, title: &str) -> Window<'a> {
    let mut window = core.window();
    window.click(title);
    window.click("Panel");
    window.see("Open a panel");
    window.key(Modifiers::NONE, Key::A);
    window
}

/// Presses a tool of a row, which shows once the pointer is on it.
fn tool(window: &mut Window, row: &str, name: &str) {
    window.until(row, |window| window.query_by_role_and_label(Role::Button, row).is_some());
    window.hover(row);
    window.click(name);
}

/// Waits for the row with this name to say this too.
fn tells(window: &mut Window, row: &str, says: &str) {
    window.until(says, |window| {
        let mut rows = window.query_all_by_label_contains(row);
        rows.any(|row| {
            let node = row.accesskit_node();
            [node.label(), node.value(), node.description()].into_iter().flatten().any(|said| said.contains(says))
        })
    });
}

/// Stops it for good, in the question. An answer still being written has a button of that name too.
pub(super) fn confirms(window: &mut Window) {
    window.hit("the button of the question", |window| {
        let stays = window.query_by_role_and_label(Role::Button, "Cancel")?.rect().center().y;
        let mut stops = window.query_all_by_role_and_label(Role::Button, "Stop").map(|button| button.rect());
        stops.find(|place| place.y_range().contains(stays))
    });
}

#[test]
fn a_person_is_asked_before_work_stops() {
    let Some(core) = Core::paced("stops", 0) else { return };
    let thread = core.conversation("Count the bikes", SPAWNS);
    let steps =
        json!([{ "id": "count", "task": "/ask how many?" }, { "id": "tell", "task": "/after", "after": ["count"] }]);
    core.does::<workflows::Start>(
        json!({ "threadId": thread, "plan": { "name": "Tour", "steps": steps }, "requestId": "1" }),
    );
    let mut window = beside(&core, "Count the bikes");
    // A row that comes takes the pointer from the one under it, and its tools go with it.
    window.see("Waiting on 2 subagents, 2 need you");
    tool(&mut window, "Station", "Stop: Station");
    window.see("What it is doing now is lost.");
    // A key pressed too soon loses nothing.
    window.key(Modifiers::NONE, Key::Enter);
    window.gone("Stop \"Station\"?");
    assert!(window.harness.query_by_label("Ended").is_none(), "it goes on");
    tool(&mut window, "Station", "Stop: Station");
    confirms(&mut window);
    window.see("Ended");
}

#[test]
fn the_row_of_a_subagent_says_what_it_used_and_what_it_gave() {
    let Some(core) = Core::paced("gave", 0) else { return };
    let spawn = "/run boite delegate spawn Forty bikes --title Station\nI wait for it";
    core.rests(core.conversation("Count the bikes", spawn));
    let mut window = beside(&core, "Count the bikes");
    window.see("Ended");
    tells(&mut window, "Station", " tokens");
    window.until("what it used", |window| draws(window, " tokens"));
    window.until("what it gave", |window| draws(window, "Result "));
}

#[test]
fn a_workflow_alone_is_told_by_its_name_and_when_it_began() {
    let Some(core) = Core::paced("alone", 0) else { return };
    let thread = core.conversation("Plan the tour", "Now");
    core.rests(thread);
    let plan = json!({ "name": "Tour", "steps": [{ "id": "count", "task": "[sleep:600000] Counted." }] });
    core.does::<workflows::Start>(json!({ "threadId": thread, "plan": plan, "requestId": "1" }));
    let mut window = core.window();
    window.click("Plan the tour");
    window.see("Tour: Running · 0 of 1 done · started ");
    window.see("Stop workflows");
    assert!(!draws(&window.harness, "Waiting on 1"), "its name says it");
    window.click("View subagents");
    tells(&mut window, "Tour", "0 of 1 done · started ");
    window.until("how many are at work", |window| draws(window, "1 at work"));
    window.click("Stop subagents");
    window.see("Stop the subagents?");
    confirms(&mut window);
    // It goes on once they are resumed.
    window.until("that it is held", |window| draws(window, "1 paused"));
    tells(&mut window, "Tour", "Paused");
}

#[test]
fn a_subagent_whose_wait_was_cut_short_goes_on_when_asked() {
    let Some(core) = Core::paced("cut", 0) else { return };
    let thread = core.conversation("Paint the shed", "/run boite delegate spawn /drop 1 gone --title Brush\nIt dries");
    core.rests(thread);
    let mut window = beside(&core, "Paint the shed");
    tells(&mut window, "Resume", "ended without reporting back: the task failed");
    window.click("Resume");
    window.gone("Resume");
    window.click("Brush");
    // What it was told, in its own conversation.
    window.see("ended without waking you: the task failed. Check how it ended");
}

#[test]
fn what_a_conversation_may_start_is_set_beside_it() {
    let Some(core) = Core::paced("may", 0) else { return };
    let thread = core.conversation("Mow the lawn", "Now");
    core.rests(thread);
    let config = || {
        let all = core
            .runtime
            .block_on(core.client.call::<api::team::Get>(&api::threads::ThreadParams { thread_id: thread }));
        all.unwrap().config
    };
    let mut window = beside(&core, "Mow the lawn");
    window.see("No subagents yet.");
    window.press("Settings");
    window.reach("Add a model");
    window.see("Remove this model");
    let name = |window: &egui_kittest::Harness<app::App>| {
        window.query_by_role_and_label(Role::TextInput, "Model for the subagent").map(|field| field.rect())
    };
    window.hit("the name of the model", name);
    window.harness.get_by_role_and_label(Role::TextInput, "Model for the subagent").type_text(" reviews");
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the core to have the name", |_| config().profiles.iter().any(|own| own.name == "Model 1 reviews"));
    window.reach("Pause subagents");
    window.click("Resume subagents");
    window.see("Pause subagents");
    window.flip("Let this conversation start subagents");
    window.gone("Add a model");
    window.until("the word over the list", |window| window.query_by_role_and_label(Role::Label, "Off").is_some());
    window.until("the core to have it off", |_| !config().enabled);
    // It keeps what was suggested for when it is on again.
    assert_eq!(config().profiles.len(), 1);
}

/// Whether the keyboard is on the button with this name.
fn is_on(window: &egui_kittest::Harness<app::App>, name: &str) -> bool {
    window.query_by_role_and_label(Role::Button, name).is_some_and(|button| button.accesskit_node().is_focused())
}

#[test]
fn a_workflow_is_followed_step_by_step_from_the_keyboard() {
    let Some(core) = Core::paced("steps", 0) else { return };
    let thread = core.conversation("Plan the tour", "Now");
    core.rests(thread);
    let steps = json!([
        { "id": "count", "task": "/say **Forty** bikes", "checkpoint": true },
        { "id": "tell", "task": "/say All told", "after": ["count"] },
    ]);
    core.does::<workflows::Start>(
        json!({ "threadId": thread, "plan": { "name": "Tour", "steps": steps }, "requestId": "1" }),
    );
    let mut window = beside(&core, "Plan the tour");
    window.until("the workflow", |window| window.query_by_role_and_label(Role::Button, "Tour").is_some());
    window.harness.get_by_role_and_label(Role::Button, "Tour").focus();
    // The arrows are its own from the next frame on, and what heads a part is a row like the others.
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.until("the part it is in", |window| is_on(window, "Active"));
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.until("the workflow again", |window| is_on(window, "Tour"));
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the keyboard in it", |window| is_on(window, "Back to the subagents"));
    window.see("Waiting after Count.");
    let is_in = |window: &egui_kittest::Harness<app::App>, step: &str| {
        let mut buttons = window.query_all_by_role(Role::Button).map(|button| button.accesskit_node());
        buttons.any(|button| button.is_focused() && button.label().is_some_and(|name| name.starts_with(step)))
    };
    let is_first =
        |button: &egui_kittest::Node| button.accesskit_node().label().is_some_and(|name| name.starts_with("Count, "));
    window.harness.query_all_by_role(Role::Button).find(is_first).unwrap().focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.until("the next step", |window| is_in(window, "Tell, "));
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Not started yet.");
    window.until("the keyboard on the way back", |window| is_on(window, "Back to the graph"));
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the keyboard back in it", |window| is_in(window, "Tell, "));
    window.click("Continue");
    window.gone("Continue");
    window.press("Tell, ");
    window.see("All told");
    window.click("Back to the graph");
    window.see("Back to the subagents");
    window.harness.get_by_role_and_label(Role::Button, "Back to the subagents").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Escape);
    window.until("the keyboard back on its row", |window| is_on(window, "Tour"));
}

/// An agent with two models, that can sit on a council.
fn jury(folder: &Path) {
    let profile = json!({ "executable": [{ "kind": "file", "value": program().unwrap() }] });
    let agent = json!({
        "schemaVersion": 1, "id": "jury", "name": "Jury", "shortName": "Jury", "protocol": "echo",
        "models": [{ "id": "small", "name": "SMALL" }, { "id": "large", "name": "LARGE" }],
        "capabilities": { "approvals": true, "hooks": false, "checkpoint": false, "images": true,
            "planMode": true, "resume": true },
        "auth": { "kind": "none" },
        "roots": ["{isolationDir}"],
        "profiles": { std::env::consts::OS: profile },
    });
    let own = folder.join("data/providers");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("jury.json"), agent.to_string()).unwrap();
}

#[test]
fn a_person_writes_to_the_members_of_a_council() {
    let Some(core) = Core::among("council", 0, |folder| {
        jury(folder);
        Vec::new()
    }) else {
        return;
    };
    let thread = core.conversation("Judge the plan", "Now");
    core.rests(thread);
    let council = core.does::<council::Start>(json!({
        "threadId": thread, "request": "Is it good?", "models": ["jury/small", "jury/large"],
        "roles": { "jury/small": "Score: 8/10", "jury/large": "/hear" },
    }));
    let mut window = core.window();
    window.click("Judge the plan");
    window.click("Panel");
    window.see("Open a panel");
    window.key(Modifiers::NONE, Key::O);
    window.see("LARGE is writing");
    let field = "Write to the salon · @ to address one AI";
    let says = |window: &Window, text: &str| {
        window.harness.get_by_role_and_label(Role::MultilineTextInput, field).focus();
        window.harness.get_by_role_and_label(Role::MultilineTextInput, field).type_text(text);
    };
    let value = |window: &egui_kittest::Harness<app::App>| {
        window.query_by_role_and_label(Role::MultilineTextInput, field).and_then(|field| field.value())
    };
    says(&window, "@la");
    window.harness.step();
    window.see("@LARGE, LARGE");
    window.key(Modifiers::NONE, Key::Enter);
    window.until("her handle", |window| value(window).as_deref() == Some("@LARGE "));
    says(&window, "mind the brakes");
    window.see("Only LARGE reads it, next round.");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("To LARGE only");
    window.until("an empty field", |window| value(window).is_none_or(|text| text.is_empty()));
    window.click("Close this round");
    window.see("Round 1 is done.");
    window.see("Council review");
    // The last answer cannot come to the top of the room, which is no reason to draw it for ever.
    // The limits may be read in one of these seconds, which a turn that ended asks for.
    assert!((0..3).any(|_| left_alone(&mut window, Duration::from_secs(1)) < 5));

    // It ends while something is being written, which stays to be read and copied.
    says(&window, "One more thing");
    window.harness.step();
    core.does::<council::Stop>(json!({ "councilId": council.id }));
    window.see("Not sent: the council ended first.");
    assert_eq!(value(&window.harness).as_deref(), Some("One more thing"));
    // The next window opens there, and still has it.
    window.leaves();
    let mut window = core.window();
    window.until("what was written", |window| value(window).as_deref() == Some("One more thing"));
}

#[test]
fn a_task_that_waits_for_a_person_says_so() {
    let Some(core) = Core::paced("claimed", 0) else { return };
    let thread = core.conversation("Open the shed", "Now");
    core.rests(thread);
    core.does::<todos::Add>(json!({ "threadId": thread, "text": "Oil the hinge" }));
    let mut window = core.window();
    window.click("Open the shed");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::K);
    window.see("Oil the hinge");
    window.harness.query_all_by_label_contains("Oil the hinge").last().unwrap().hover();
    window.harness.step();
    window.click("More actions");
    window.press("Mark it waiting on you");
    tells(&mut window, "Oil the hinge", "Awaiting you");
    window.click("Confirm it is done: Oil the hinge");
    window.see("Move back to open: Oil the hinge");
    let all = core.does::<todos::List>(json!({ "threadId": thread }));
    assert_eq!(all[0].status, todos::TodoStatus::Done);
    // More than the core takes stays in the field.
    let field = || egui_kittest::kittest::By::new().role(Role::TextInput).label("Add a todo");
    window.harness.get(field()).focus();
    window.harness.step();
    window.harness.get(field()).type_text(&"a".repeat(2001));
    window.see("A task holds at most 2000 characters, and this one has 2001.");
    window.key(Modifiers::NONE, Key::Enter);
    assert_eq!(window.harness.get(field()).value().map(|text| text.len()), Some(2001));
}

#[test]
fn a_person_sets_who_a_conversation_is_linked_with() {
    let Some(core) = Core::paced("linked", 0) else { return };
    let thread = core.conversation("Fix the gate", "Now");
    core.rests(thread);
    core.rests(core.conversation("Paint the fence", "Now"));
    let config = || core.does::<talk::Get>(json!({ "threadId": thread })).config;
    let mut window = core.window();
    window.click("Fix the gate");
    window.click("Panel");
    window.see("Open a panel");
    window.key(Modifiers::NONE, Key::M);
    window.see("No message with another agent yet.");
    window.click("Linked conversations");
    window.flip("Linked conversations");
    window.until("the core to have it off", |_| config().mode == Mode::Off);
    window.see("Linked conversations is Off for this conversation");
    window.flip("Linked conversations");
    window.until("the core to have it on", |_| config().mode == Mode::Brief);
    window.click("Advanced settings");
    window.see("Authorized contacts");
    window.see("Paint the fence");
    window.fill("Resources and responsibilities", "The gate and its key");
    window.until("the core to have what it owns", |_| config().resources == "The gate and its key");
    let was = config().remote;
    window.flip("Across projects and machines");
    window.until("the core to have its reach", |_| config().remote != was);
    window.reach("Pause coordination");
    window.until("the core to have it paused", |_| config().paused);
    window.until("the word over the letters", |window| {
        window.query_all_by_role_and_label(Role::Label, "Paused").count() > 1
    });
    window.see("Linked conversations are paused. Open Linked conversations to resume them.");
    // What was set is all still there.
    let Config { mode, resources, .. } = config();
    assert_eq!((mode, &*resources), (Mode::Brief, "The gate and its key"));
}

#[test]
fn the_incidents_of_an_agent_stand_beside_it() {
    let Some(core) = Core::paced("raised", 0) else { return };
    let thread = core.conversation("Test the bell", "Now");
    core.rests(thread);
    let mut window = core.window();
    window.switch("Incidents");
    window.click("Test the bell");
    window.click("Panel");
    window.see("Open a panel");
    window.key(Modifiers::NONE, Key::I);
    window.see("This agent has not created or resolved any incidents yet.");
    core.goes_on(thread, "/run boite report The bell is mute --priority P1\nDone");
    tells(&mut window, "!1 The bell is mute", "Created by this agent");
    window.press("!1 The bell is mute");
    // On the page of all of them, where a person takes it.
    window.see("Take it");
}
