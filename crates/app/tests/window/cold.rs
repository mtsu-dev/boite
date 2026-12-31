//! A long conversation whose provider forgot it: whether it is made short before the next message.

use super::{Core, Window};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::{By, Queryable};

const ASKS: &str = "Compact this 90K token conversation before sending?";
/// Remembered for a second, and long enough to ask.
const LONG: &str = "/cached 1 5000\n/context 90000\nLong words";

fn holds(window: &mut Window, text: &str) {
    window.until(&format!("{text:?} in the box"), |window| {
        window.get_by_role(Role::MultilineTextInput).value().unwrap_or_default() == text
    });
}

/// By the person, then by the agent. The rail of the prompts says it too, on a button.
fn said_twice(window: &mut Window, what: &str, text: &str) {
    let said = || By::new().role(Role::Label).label_contains(text);
    window.until(what, |window| window.query_all(said()).count() == 2);
}

#[test]
fn a_person_chooses_what_a_message_to_a_forgotten_conversation_does() {
    let Some(core) = Core::paced("cold", 0) else { return };
    let thread = core.conversation("Forgotten", LONG);
    core.rests(thread);
    let mut window = core.window();
    window.click("Forgotten");
    window.see("Long words");
    window.gone("Stop");
    // The second it is remembered for.
    window.wait();
    window.write("Go on");
    window.see(ASKS);
    window.fits(&["Compact, then send", "Send as is", "Cancel"]);
    window.click("Cancel");
    window.gone("Send as is");
    holds(&mut window, "Go on");
    window.write("");
    window.see(ASKS);
    window.click("Compact, then send");
    holds(&mut window, "");
    said_twice(&mut window, "a summary, then the answer", "Go on");
    core.rests(thread);
    let compactions =
        core.threads().into_iter().filter(|one| one.context.as_ref().is_some_and(|read| read.tokens < 60_000));
    assert_eq!(compactions.count(), 1, "the message went behind a summary");
}

#[test]
fn the_choice_is_kept_and_changed_in_the_settings() {
    let Some(core) = Core::paced("cold-kept", 0) else { return };
    let thread = core.conversation("Forgotten", LONG);
    core.rests(thread);
    let mut window = core.window();
    window.click("Forgotten");
    window.see("Long words");
    window.gone("Stop");
    window.wait();
    window.write("One");
    window.see(ASKS);
    window.take(Role::CheckBox, "Remember my choice on this device");
    window.click("Send as is");
    said_twice(&mut window, "the answer", "One");
    let kept = std::fs::read_to_string(core.folder.join("data/window.json")).unwrap();
    assert!(kept.contains("\"cold\":\"send\""), "{kept}");
}

#[test]
fn sending_and_going_on_asks_as_well() {
    let Some(core) = Core::paced("cold-goes", 0) else { return };
    let thread = core.conversation("Forgotten", LONG);
    core.rests(thread);
    let mut window = core.window();
    window.click("Forgotten");
    window.see("Long words");
    window.gone("Stop");
    window.wait();
    window.harness.get_by_role(Role::MultilineTextInput).type_text("Go on");
    window.harness.step();
    window.key(Modifiers::COMMAND, Key::Enter);
    window.see(ASKS);
    holds(&mut window, "Go on");
    window.click("Send as is");
    // The conversation stays in view, and the message is with its agent.
    window.see("Long words");
    holds(&mut window, "");
    said_twice(&mut window, "the answer", "Go on");
    assert!(window.harness.query_by_label_contains("Start a conversation in").is_none());
}

fn lower(window: &mut Window) {
    window.click("Effort: High");
    window.until("its slider", |window| window.query_by_role(Role::Slider).is_some_and(|it| it.is_focused()));
    window.key(Modifiers::NONE, Key::ArrowLeft);
}

/// The same of a long one that is still remembered, when what it runs on changes.
#[test]
fn a_change_that_has_a_long_conversation_read_again_is_asked_about() {
    const REBUILDS: &str = "Rebuild the cache of a 150K token conversation?";
    let Some(core) = Core::paced("rebuilt", 0) else { return };
    let thread = core.conversation("Remembered", "/cached 3600 5000\n/context 150000\nLong words");
    core.rests(thread);
    let mut window = core.window();
    window.click("Remembered");
    window.see("Long words");
    window.gone("Stop");
    let effort = || core.threads()[0].effort.clone();
    lower(&mut window);
    window.see(REBUILDS);
    window.click("Keep as is");
    window.gone(REBUILDS);
    assert_eq!(effort(), None);
    lower(&mut window);
    window.see(REBUILDS);
    window.click("Change");
    window.gone(REBUILDS);
    window.see("Effort: Low");
    window.until("the core has it", |_| effort().as_deref() == Some("low"));
}
