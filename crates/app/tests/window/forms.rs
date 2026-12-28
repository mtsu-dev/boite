//! The cards of the settings: what stands on one line, and what a card says of where it applies.

use super::{App, Core};
use egui::{Rect, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};

fn place(window: &Harness<App>, role: Role, name: &str) -> Rect {
    window.get_by_role_and_label(role, name).rect()
}

#[test]
fn the_limits_of_the_memory_are_two_by_two_and_the_tasks_after_them() {
    let Some(core) = Core::paced("limits-in-pairs", 60_000) else { return };
    core.conversation("Paint the shed", "One two three four");
    let mut window = core.window();
    window.page("Memory and processes");
    window.see("Protection status");
    let field = |window: &Harness<App>, name| place(window, Role::TextInput, name);
    let [cpu, budget, cap, reserve] =
        ["CPU cap", "Memory budget for all agents", "Memory cap per conversation", "Memory reserved for other apps"]
            .map(|name| field(&window.harness, name));
    assert!(cpu.center().y == budget.center().y && cpu.right() < budget.left(), "{cpu} {budget}");
    assert!(cap.center().y == reserve.center().y && cap.right() < reserve.left(), "{cap} {reserve}");
    assert!(budget.bottom() < cap.top(), "{budget} {cap}");
    // To end what a conversation runs is asked about first.
    window.reach("Kill tree");
    window.see("Kill every process of this conversation?");
    window.reach("Cancel");
    window.gone("Kill every process of this conversation?");
    window.until("the program", |window| window.query_all_by_label_contains(", PID ").next().is_some());
}

#[test]
fn each_card_of_the_experiments_says_where_it_applies_and_the_server_takes_a_key() {
    let Some(core) = Core::start("experiments") else { return };
    let mut window = core.window();
    window.page("Experiments");
    window.see("For this device only");
    window.until("the machine", |window| window.query_by_label_contains("For agents on ").is_some());
    assert!(window.harness.query_by_label("Server key").is_none(), "nothing asks for it yet");
    window.flip("Dexter pointer");
    window.fill("Server key", "fixture-key");
    window.wait();
    window.reach("Save key");
    window.see("A key is saved");
    window.gone("Save key");
    window.reach("Remove key");
    window.reach("Confirm: Remove key");
    window.gone("A key is saved");
}

#[test]
fn a_profile_is_added_on_one_line_and_the_voice_says_what_it_is_for() {
    let Some(core) = Core::start("one-line") else { return };
    let mut window = core.window();
    window.page("Browser");
    window.until("the field", |window| window.query_by_role_and_label(Role::TextInput, "New profile name").is_some());
    let (field, button) = (
        place(&window.harness, Role::TextInput, "New profile name"),
        place(&window.harness, Role::Button, "Add profile"),
    );
    assert!(field.center().y == button.center().y && field.right() < button.left(), "{field} {button}");
    window.reach("Voice");
    window.see("Record a note or dictate text beside Send");
}
