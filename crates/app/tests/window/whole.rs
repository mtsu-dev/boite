//! What a mochi is kept in, what it may do and when it begins again.

use super::{
    super::speed::{frame, left_alone, told},
    Core, Window,
};
use api::{
    mochis::{Ensure, Get, GetBrain, SaveBrain},
    notebooks,
    routines::{self, Schedule},
};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;
use std::time::Duration;

impl Window<'_> {
    /// What is written in a field.
    fn written(&self, name: &str) -> Option<String> {
        let roles = [Role::TextInput, Role::MultilineTextInput];
        let field = roles.into_iter().find_map(|role| self.harness.query_by_role_and_label(role, name));
        field.and_then(|field| NodeT::accesskit_node(&field).value())
    }
}

#[test]
fn what_holds_for_every_mochi_is_on_one_page() {
    let Some(core) = Core::paced("whole-engine", 0) else { return };
    let ids = ["Olive", "Basil"].map(|name| core.mochi(name, None));
    let known = || core.call::<Get>(json!({}));
    let mut window = core.window();
    window.press("Olive, Done");
    window.click("New mochi");
    window.press("Engine settings");
    window.until("a switch for each account", |window| window.query_all_by_role(Role::Switch).count() > 1);
    // The account is for all of them, then for those of today, then for one.
    let account = known().profiles[0].own.selection.account_id;
    let of = |known: &api::mochis::Snapshot| {
        known.account_grants.iter().find(|grant| grant.account_id == account).and_then(|grant| grant.agent_ids.clone())
    };
    let called = window
        .harness
        .query_all_by_role(Role::Switch)
        .filter_map(|switch| switch.accesskit_node().label())
        .find(|name| name.to_lowercase().starts_with("echo"))
        .expect("the switch of the account");
    window.picks(Role::Switch, &called);
    window.until("those of today", |_| of(&known()).is_some_and(|ids| ids.len() == 2));
    window.reach("Basil");
    window.until("only one", |_| of(&known()) == Some(vec![ids[0]]));
    // Their folders go where a person says, and what the core refuses stays written.
    core.mochis_rest();
    let folder = core.folder.join("brains");
    window.fill("Folder on this machine", "not/a/whole/path");
    window.reach("Move brains here");
    window.see("expected an absolute folder");
    assert_eq!(window.written("Folder on this machine").as_deref(), Some("not/a/whole/path"));
    window.fill("Folder on this machine", &folder.display().to_string());
    window.reach("Move brains here");
    window.until("the folder", |_| known().brain_root.custom);
    assert!(folder.is_dir());
    window.reach("Use default");
    window.until("the first folder", |_| !known().brain_root.custom);
    // It asks before it stops them all.
    window.reach("Stop this core");
    window.see("Reopen Boite on the host");
    window.click("Cancel");
    window.gone("Cancel");
}

#[test]
fn a_rule_that_cannot_be_kept_stays_where_it_was_written() {
    let Some(core) = Core::paced("whole-rules", 0) else { return };
    core.mochi("Olive", None);
    let alone = || core.call::<Get>(json!({})).profiles[0].own.rights.clone().map(|rights| rights.alone);
    let before = alone();
    let mut window = core.window();
    window.press("Olive, Done");
    window.press("Olive's settings");
    window.fill("Alone", "read\nRead");
    // As the list says it, whatever the case it was written in.
    window.see("\"read\" is listed twice: keep it once.");
    assert_eq!(window.written("Alone").as_deref(), Some("read\nRead"));
    assert_eq!(alone(), before);
    window.fill("Alone", "read\npush");
    window.until("the rules", |_| alone().is_some_and(|rules| rules == ["read", "push"]));
    let twice = |window: &egui_kittest::Harness<app::App>| window.query_by_label_contains("listed twice").is_some();
    window.until("a list without a fault", |window| !twice(window));
}

#[test]
fn a_routine_says_when_it_comes_before_it_is_kept() {
    let Some(core) = Core::paced("whole-routine", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.press("Olive's settings");
    window.reach("Add a routine");
    window.see("Next: ");
    window.fill("What should it do?", "/say Good morning.");
    window.fill("At", "nine");
    window.see("Write a time as 09:00.");
    window.fill("At", "08:15");
    window.see("Every day at 8:15 AM");
    window.reach("Plan it");
    let routine = || core.call::<Get>(json!({})).routines.into_iter().find(|one| one.prompt == "/say Good morning.");
    window.until("the routine", |_| routine().is_some());
    let routine = routine().unwrap();
    assert_eq!(routine.name, "/say Good morning.");
    assert!(matches!(routine.schedule, Schedule::Daily { time, .. } if time == "08:15"));
}

#[test]
fn the_brief_that_boite_made_is_changed_from_what_it_is() {
    let Some(core) = Core::paced("whole-brief", 0) else { return };
    let id = core.mochi("Olive", None);
    let brief = || core.call::<Get>(json!({})).routines.into_iter().find(|one| one.builtin.is_some());
    if brief().is_none() {
        core.call::<routines::Save>(json!({ "value": {
            "agentId": id, "name": "Morning brief", "prompt": "/say Fine.", "enabled": true, "builtin": "morning",
            "schedule": { "kind": "daily", "time": "09:00", "timezone": "UTC" },
        } }));
    }
    let mut window = core.window();
    window.press("Olive, Done");
    window.click("Info");
    window.click("Edit");
    window.fill("At", "08:15");
    window.reach("Save");
    let is_new = |one: routines::Routine| matches!(one.schedule, Schedule::Daily { time, .. } if time == "08:15");
    window.until("the new time", |_| brief().is_some_and(is_new));
    window.see("Morning brief");
}

#[test]
fn a_new_session_reads_the_note_and_a_notebook_opens() {
    let Some(core) = Core::paced("whole-session", 0) else { return };
    let olive = core.mochi("Olive", None);
    core.call::<notebooks::Write>(
        json!({ "agentId": olive, "name": "garden", "about": "The garden", "text": "Basil likes the sun." }),
    );
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Copy");
    window.click("Actions of Olive");
    window.click("Brain");
    window.reach("Read garden");
    window.see("Basil likes the sun.");
    window.click("Back to the conversation");
    window.click("Actions of Olive");
    window.click("New session");
    window.see("New session with Olive?");
    // The keyboard is there from the start.
    window.harness.event(egui::Event::Text("The roof is half done.".into()));
    window.harness.step();
    window.see("22 / 4000");
    window.fits(&["New session", "Cancel"]);
    window.click("New session");
    window.gone("Cancel");
    window.write("Here again.");
    // This agent says all that it was given.
    let thread = core.call::<Get>(json!({})).sessions[0].thread_id;
    let last = || {
        let open = core.call::<api::threads::Get>(json!({ "threadId": thread })).read().unwrap();
        open.shown.messages.last().unwrap().text().to_string()
    };
    window.until("the answer with the note", |_| {
        let last = last();
        last.contains("The roof is half done.") && last.contains("Here again.")
    });
}

#[test]
fn a_mochi_of_boite_goes_back_to_how_it_came() {
    let Some(core) = Core::paced("whole-builtin", 0) else { return };
    core.mochi("Olive", None);
    core.call::<api::settings::Set>(json!({ "contacts": true }));
    let selection = core.call::<Get>(json!({})).profiles[0].own.selection.clone();
    let made = core.call::<Ensure>(json!({ "kind": "contacts", "name": "Operator", "selection": selection }));
    let brain = || core.call::<GetBrain>(json!({ "agentId": made.id }));
    core.call::<SaveBrain>(json!({
        "agentId": made.id, "instructions": brain().instructions, "memory": "- Tuesdays are quiet.",
        "expectedRevision": brain().revision,
    }));
    let mut window = core.window();
    window.until("its face", |window| window.query_all_by_label_contains("Operator").next().is_some());
    let face = window.harness.query_all_by_label_contains("Operator").next().unwrap();
    let face = face.accesskit_node().label().unwrap();
    window.click(&face);
    window.press("Operator's settings");
    window.see("Built-in");
    // What Boite says of it is not its person's to write.
    let locked = |window: &Window, role, name| {
        let field = window.harness.query_by_role_and_label(role, name);
        field.is_some_and(|field| field.accesskit_node().is_disabled())
    };
    window.see("Its standing instructions");
    assert!(locked(&window, Role::TextInput, "Role"));
    window.click("Back to the conversation");
    window.click("Actions of Operator");
    window.click("Brain");
    window.see("Ways of working");
    assert!(locked(&window, Role::MultilineTextInput, "Ways of working"));
    window.click("Back to the conversation");
    window.press("Operator's settings");
    window.reach("Reset");
    window.see("Reset \"Operator\"?");
    // The button of the page has the same name, under the question.
    window.hit("Reset", |window| {
        window.query_all_by_role_and_label(Role::Button, "Reset").last().map(|button| button.rect())
    });
    window.until("an empty memory", |_| !brain().memory.contains("Tuesdays"));
}

/// What it is set to with three routines, three wakes and a robot being dressed, and two that are about to become one.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_settings_of_a_mochi() {
    let Some(core) = Core::paced("speed-mochi", 0) else { return };
    let olive = core.mochi("Olive", None);
    core.mochi("Basil", None);
    for nth in 0..3 {
        let schedule = json!({ "kind": "interval", "everyMinutes": 600 });
        core.call::<routines::Save>(json!({ "value": {
            "agentId": olive, "name": format!("Round {nth}"), "prompt": "/say Fine.", "enabled": true, "schedule": schedule,
        } }));
        core.call::<api::triggers::Save>(json!({ "value": {
            "agentId": olive, "name": format!("Bell {nth}"), "prompt": "/say Heard.", "enabled": true,
            "cooldownSeconds": 60, "source": { "kind": "webhook" },
        } }));
    }
    let mut window = core.window();
    window.press("Olive, ");
    let mut opened = Vec::new();
    for _ in 0..10 {
        window.press("Olive's settings");
        (0..20).for_each(|_| frame(&mut window, &mut opened));
        window.click("Back to the conversation");
        window.harness.run_steps(5);
    }
    told("opening its settings", opened);
    window.press("Olive's settings");
    window.see("Bell 2");
    let mut scrolled = Vec::new();
    for _ in 0..10 {
        for last in [true, false] {
            let buttons = || window.harness.get_all_by_role(Role::Button);
            let to = if last { buttons().last() } else { buttons().find(|one| one.rect().left() > 400.0) };
            to.unwrap().scroll_to_me();
            (0..30).for_each(|_| frame(&mut window, &mut scrolled));
        }
    }
    told("scrolling them", scrolled);
    left_alone(&mut window, Duration::from_secs(20));
    window.reach("Customize");
    let mut dressed = Vec::new();
    (0..120).for_each(|_| frame(&mut window, &mut dressed));
    told("every robot it can be", dressed);
    left_alone(&mut window, Duration::from_secs(20));
    window.click("Back to the conversation");
    window.click("Actions of Olive");
    window.click("Merge into one");
    window.see("Merge mochis");
    let mut merges = Vec::new();
    (0..120).for_each(|_| frame(&mut window, &mut merges));
    told("what a merge says", merges);
    left_alone(&mut window, Duration::from_secs(20));
}
