//! What a person does without looking for a button: the commands of the box, those of the window, and their keys.

use super::{Core, Window};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable;
use std::{path::Path, process::Command};

const BOTH: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

fn written(window: &Window) -> Option<String> {
    window.harness.get_by_role(Role::MultilineTextInput).value()
}

#[test]
fn a_goal_is_set_and_put_away_from_the_box() {
    let Some(core) = Core::paced("goal", 60) else { return };
    core.conversation("A long work", "Hello");
    let mut window = core.window();
    window.click("A long work");
    window.see("Hello");
    window.gone("Stop");
    window.write("/goal Every test passes");
    window.see("Goal");
    window.click("Pause");
    window.see("Paused");
    window.click("Remove");
    window.gone("Remove");
}

#[test]
fn a_question_beside_the_turn_leaves_the_conversation_as_it_was() {
    let Some(core) = Core::start("aside") else { return };
    core.conversation("The work", "Hello");
    let mut window = core.window();
    window.click("The work");
    window.see("Hello");
    window.gone("Stop");
    // Enter takes the command of the list, then says what it wants.
    window.write("/btw");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Type a question after /btw");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("what is this folder?");
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Side question");
    window.until("an empty box", |window| {
        window.get_by_role(Role::MultilineTextInput).value().is_none_or(|text| text.is_empty())
    });
}

#[test]
fn the_subagents_are_stopped_above_the_box() {
    let Some(core) = Core::paced("strip", 60) else { return };
    let slow = "/run boite delegate spawn [sleep:60000] Counted. --title Station\nI wait for it";
    core.conversation("Count the bikes", slow);
    let mut window = core.window();
    window.click("Count the bikes");
    window.see("Waiting on a subagent");
    window.click("Stop subagents");
    window.gone("Stop subagents");
}

#[test]
fn keys_put_a_message_aside_and_run_what_the_search_lists() {
    let Some(core) = Core::start("chords") else { return };
    core.conversation("The first one", "Hello");
    let mut window = core.window();
    window.click("The first one");
    window.see("Hello");
    window.gone("Stop");
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Not now");
    window.harness.step();
    window.key(BOTH, Key::S);
    window.harness.step();
    assert_eq!(written(&window).unwrap_or_default(), "", "it is aside");
    window.key(BOTH, Key::S);
    window.harness.step();
    assert_eq!(written(&window).as_deref(), Some("Not now"), "and back");
    // A command found by its name does what its key does.
    window.key(Modifiers::COMMAND, Key::K);
    window.harness.step();
    window.harness.get_by_role(Role::TextInput).type_text("sidebar");
    window.harness.step();
    window.click("Show or hide the sidebar");
    window.gone("Settings");
    window.key(Modifiers::COMMAND, Key::S);
    window.see("Settings");
}

#[test]
fn escape_shuts_the_search_and_leaves_the_turn_at_work() {
    let Some(core) = Core::start("escape") else { return };
    core.conversation("A slow one", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.click("A slow one");
    window.see("Stop");
    window.key(Modifiers::COMMAND, Key::K);
    window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.step();
    window.key(Modifiers::NONE, Key::Escape);
    window.wait();
    window.until("the end of the search", |window| window.query_by_role(Role::TextInput).is_none());
    window.see("Stop");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Stop");
}

/// A folder with a commit, where a worktree can begin.
fn repository(folder: &Path) -> Vec<(&'static str, String)> {
    let git = |args: &[&str]| {
        let own = ["-c", "user.name=Ada", "-c", "user.email=ada@example.org"];
        let done = Command::new("git").arg("-C").arg(folder.join("site")).args(own).args(args).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };
    git(&["init", "-b", "main"]);
    git(&["commit", "--allow-empty", "-m", "First"]);
    Vec::new()
}

#[test]
fn a_new_conversation_begins_in_a_worktree() {
    let Some(core) = Core::among("worktree", 15, repository) else { return };
    core.conversation("In the folder", "Hello");
    let mut window = core.window();
    window.click("In the folder");
    window.see("Hello");
    window.key(Modifiers::COMMAND, Key::N);
    window.click("Add to the message");
    window.until("the switch", |window| window.query_by_role_and_label(Role::CheckBox, "Worktree").is_some());
    window.harness.get_by_role_and_label(Role::CheckBox, "Worktree").click();
    window.harness.step();
    window.key(Modifiers::NONE, Key::Escape);
    window.write("Work apart");
    let apart = |thread: &api::threads::Thread| thread.branch.is_some() && thread.cwd.contains("worktree");
    window.until("the conversation in its worktree", |_| core.threads().iter().any(apart));
}
