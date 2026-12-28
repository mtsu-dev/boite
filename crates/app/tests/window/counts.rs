//! How many subagents a conversation has and who they are: the same everywhere, and in few words.

use super::{Core, Window};
use api::{ThreadId, team::StopTeam, workflows};
use egui::{Key, Modifiers, Shape, accesskit::Role, epaint::ClippedShape};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;

const SLOW: &str = "[sleep:600000] Counted.";

/// Four at work, one that waits for a command, and a workflow whose seven steps are at work together.
fn twelve(core: &Core) -> ThreadId {
    let spawns = |(name, does): (&str, &str)| format!("/run boite delegate spawn {does} --title {name}\n");
    let own = ["North", "South", "East", "West"].map(|name| (name, SLOW));
    let own: String = own.into_iter().chain([("Builder", "/leave 600000 the build")]).map(spawns).collect();
    let thread = core.conversation("Count the bikes", &(own + "They count"));
    let step = |nth: usize| json!({ "id": format!("part-{nth}"), "task": SLOW });
    let steps: Vec<_> = (1..=7).map(step).collect();
    let plan = json!({ "name": "Tour", "steps": steps, "limits": { "maxConcurrent": 7 } });
    core.does::<workflows::Start>(json!({ "threadId": thread, "plan": plan, "requestId": "tour" }));
    thread
}

/// The row of the list, the line over the box and the title bar all say this many.
fn says(window: &mut Window, count: usize) {
    let (row, line) = (format!("{count} subagents at work"), format!("Waiting on {count} subagents"));
    let button = |window: &Harness<app::App>, says: &str| {
        let mut all = window.query_all_by_label_contains(says);
        all.any(|one| one.accesskit_node().role() == Role::Button)
    };
    window.until(&row, |window| button(window, &row));
    window.until(&line, |window| button(window, &line));
}

/// Whether these words are on the screen, for what is drawn and has no name of its own.
pub(super) fn draws(window: &Harness<app::App>, words: &str) -> bool {
    let is_it = |one: &ClippedShape| matches!(&one.shape, Shape::Text(one) if one.galley.text().contains(words));
    window.output().shapes.iter().any(is_it)
}

#[test]
fn every_count_of_subagents_is_the_same() {
    let Some(core) = Core::paced("twelve", 0) else { return };
    let thread = twelve(&core);
    let mut window = core.window();
    window.click("Count the bikes");
    says(&mut window, 12);
    // The workflow is a group in the rows over the line, then come the others.
    window.press("Waiting on 12 subagents");
    window.see("Tour: 0 of 7 done");
    window.see("part-7: ");
    assert!(window.harness.query_all_by_label_contains("Tour · part-7: ").next().is_none(), "the group says it once");
    window.see("Stop all");
    window.see("Builder: Waiting for a command");
    // They end one by one.
    let named = |name: &str| core.threads().iter().find(|one| one.title == name).map(|one| one.id).unwrap();
    for (name, left) in [("North", 11), ("Builder", 10)] {
        core.does::<StopTeam>(json!({ "threadId": thread, "agentId": named(name) }));
        says(&mut window, left);
    }
    drop(window);
    // The window opens on the same conversation.
    let mut window = core.window();
    says(&mut window, 10);
    let runs = core.does::<workflows::List>(json!({ "threadId": thread }));
    let stop = json!({ "threadId": thread, "runId": runs[0].id, "action": "stop" });
    core.does::<workflows::Control>(stop);
    says(&mut window, 3);
}

#[test]
fn the_panel_says_how_many_work_and_stops_them_all() {
    let Some(core) = Core::paced("head", 0) else { return };
    twelve(&core);
    let mut window = core.window();
    window.click("Count the bikes");
    says(&mut window, 12);
    let title = |window: &Harness<app::App>| {
        let is_it = |one: &ClippedShape| matches!(&one.shape, Shape::Text(one) if one.galley.text() == "12 subagents");
        window.output().shapes.iter().any(is_it)
    };
    window.until("how many the title bar says", title);
    window.click("View subagents");
    window.until("how many are at work", |window| draws(window, "12 at work"));
    window.see("Active");
    window.click("Stop subagents");
    super::crew::confirms(&mut window);
    window.see("Ended");
    window.until("that none works", |window| !draws(window, " at work") && draws(window, "1 paused"));
}

#[test]
fn one_subagent_is_told_by_its_name_and_what_it_does() {
    let Some(core) = Core::paced("named", 0) else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn /ask now? --title Station\nI wait for it");
    let mut window = core.window();
    window.click("Count the bikes");
    window.see("Station: Needs you");
    assert!(window.harness.query_all_by_label_contains("1 working").next().is_none(), "a count of one says nothing");
    window.press("Station: Needs you");
    window.see("now?");
}

#[test]
fn the_list_says_what_one_waits_for() {
    let Some(core) = Core::paced("awaits", 0) else { return };
    let spawn = "/run boite delegate spawn /leave 600000 the build --title Builder\nI wait for it";
    core.conversation("Count the bikes", spawn);
    let mut window = core.window();
    window.click("Count the bikes");
    window.see("Builder: Waiting for a command");
    window.click("View subagents");
    window.until("what it waits for under its name", |window| draws(window, "Waiting on the build"));
    window.until("what it waits for in the list", |window| {
        let mut rows = window.query_all_by_role_and_label(Role::Button, "Builder");
        rows.any(|row| row.accesskit_node().description().is_some_and(|said| said.contains("Waiting on the build")))
    });
}

#[test]
fn those_of_an_earlier_turn_keep_their_card() {
    let Some(core) = Core::paced("waves", 0) else { return };
    let spawns = |name: &str| format!("/run boite delegate spawn Counted --title {name}\n{name} counts");
    let thread = core.conversation("Count the bikes", &spawns("Station"));
    core.rests(thread);
    let mut window = core.window();
    window.click("Count the bikes");
    window.see("Station: Done");
    core.says(thread, &spawns("Harbour"));
    let turns = |window: &mut Window, key: Key| {
        for _ in 0..6 {
            window.key(Modifiers::NONE, key);
            window.harness.run_steps(10);
        }
    };
    // It opened where its first new message is, which may be far from its end by then.
    turns(&mut window, Key::PageDown);
    window.see("Harbour: Done");
    // What was said since then, and what is still to come, pushes the first card up: it is under the first message.
    turns(&mut window, Key::PageUp);
    window.see("Station: Done");
}
