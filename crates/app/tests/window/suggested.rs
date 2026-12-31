//! What a person does with the card of an agent that asks for another value of a setting, or to have a page of them
//! looked at.

use super::{Core, Window, settings::write};
use api::{
    ThreadId,
    settings::{ConversationStorage, Prefer, Request, Set},
};
use egui::{Event, MissingGlyphPolicy, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, accesskit::Role, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::{Value, json};

const WHY: &str = "The answers are long to read here.";

impl Core {
    /// Has the agent of a conversation put a card in it.
    fn suggests(&self, thread: ThreadId, key: &str, value: Value) {
        self.call::<Request>(json!({ "threadId": thread, "reason": WHY, "key": key, "value": value }));
    }

    /// A window that draws the arrow between two values, which is in the fonts of the system: a test has none of them.
    fn reader(&self) -> Window<'_> {
        let window = self.window();
        window.harness.ctx.set_missing_glyph_policy(MissingGlyphPolicy::Tofu);
        window
    }

    /// The same of an experiment, once the window said what it has on.
    fn tries(&self, window: &mut Window, thread: ThreadId, key: &str) {
        let asked = json!({ "threadId": thread, "reason": WHY, "key": key, "value": true });
        let asked = serde_json::from_value(asked).unwrap();
        window
            .until("what is on in the window", |_| self.runtime.block_on(self.client.call::<Request>(&asked)).is_ok());
    }
}

#[test]
fn a_person_applies_the_setting_that_an_agent_suggests() {
    let Some(core) = Core::start("suggested") else { return };
    let thread = core.conversation("Help", "/say Hello.");
    let mut window = core.reader();
    window.press("Help");
    window.see("Hello.");
    core.suggests(thread, "toolSummaries", json!(true));
    window.see("Suggested setting");
    // Why, what changes and where it is.
    for said in [WHY, "Tool summaries (Claude)", "Off → On", "Conversations › Agent replies"] {
        window.see(said);
    }
    assert!(!window.is_named(Role::Button, "Answer"), "the box answers what has its own buttons");
    window.click("Apply");
    window.until("the setting", |_| core.settings().tool_summaries);
    window.see("Applied: Tool summaries (Claude) → On");
    window.gone("Suggested setting");

    // One that guards the machine says so, and is only that of the person.
    core.suggests(thread, "conversationStorage", json!("persistent"));
    window.see("Sensitive setting");
    window.see("30 days → Persistent data");
    window.see("Check this one before changing it");
    window.click("Refuse");
    window.see("Refused: Keep conversations");
    assert_eq!(core.settings().conversation_storage, ConversationStorage::ThirtyDays);

    // Its page is a click away, and what is changed there closes the card.
    let line = "Keep an agent loaded after its turn";
    core.suggests(thread, "warmProcessMinutes", json!(40));
    window.see("Released at once → 40\u{a0}minutes");
    window.click("Show in Settings");
    window.until("its line", |window| window.query_by_role_and_label(Role::TextInput, line).is_some());
    window.fill(line, "30");
    window.until("another value", |_| core.settings().warm_process_minutes.0 == 30);
    window.click("Back to conversations");
    window.see(&format!("Set otherwise: {line} → 30\u{a0}minutes"));
}

/// The window has these to itself: it switches one, and tells the core.
#[test]
fn a_person_tries_the_experiment_that_an_agent_suggests() {
    let Some(core) = Core::start("suggests-try") else { return };
    let thread = core.conversation("Help", "/say Hello.");
    let mut window = core.reader();
    window.press("Help");
    window.see("Hello.");
    core.tries(&mut window, thread, "experiment.project-categories");
    window.see("Project categories");
    window.click("Apply");
    window.until("the experiment", |_| core.kept()["experiments"] == json!(["categories"]));
    window.see("Applied: Project categories → On");

    // An app that does not have it on asks for it: nothing would come of a press here.
    // The core takes it for the one in use once it says something new.
    for language in ["en", "fr"] {
        core.call::<Prefer>(json!({ "app": "another-one", "language": language, "experiments": [] }));
    }
    core.suggests(thread, "experiment.project-categories", json!(true));
    window.see("This setting already has this value.");
    assert!(!window.is_named(Role::Button, "Apply"), "it is on already");
}

/// All of it can be read before it is applied, and what answers it stays in view.
#[test]
fn a_long_value_scrolls_between_the_title_of_its_card_and_its_buttons() {
    let Some(core) = Core::paced("suggests-long", 0) else { return };
    let text = |does: &str| (1..=60).map(|part| format!("{does} the paths of part {part}.")).collect::<Vec<_>>();
    core.call::<Set>(json!({ "compactionSummary": text("Keep").join("\n") }));
    let thread = core.conversation("Help", "/say Hello.");
    let mut window = core.reader();
    window.press("Help");
    window.see("Hello.");
    core.suggests(thread, "compactionSummary", json!(text("Drop").join("\n")));
    let last = "Drop the paths of part 60.";
    window.see(last);
    for (across, tall) in [(1280.0, 800.0), (880.0, 560.0)] {
        window.harness.set_size(vec2(across, tall));
        window.harness.run_steps(4);
        let title = window.harness.get_by_label("Suggested setting").rect();
        let apply = window.harness.get_by_role_and_label(Role::Button, "Apply").rect();
        assert!(title.top() > 0.0 && title.bottom() < apply.top() && apply.bottom() < tall, "{title}, {apply}");
        let value = |window: &Window| window.harness.get_by_label_contains(last).rect();
        assert!(value(&window).bottom() > apply.top(), "it is longer than its room");
        window.harness.event(Event::PointerMoved(title.left_bottom() + vec2(20.0, 80.0)));
        let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Modifiers::NONE);
        let source = MouseWheelSource::Unknown;
        window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, -9000.0), phase, modifiers, source });
        window.harness.run_steps(30);
        assert!(value(&window).bottom() < apply.top(), "its end is never seen");
        // Back at its beginning for the next size.
        window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, 9000.0), phase, modifiers, source });
        window.harness.run_steps(30);
    }
}

/// The administrator decided it: the card says so, as its page does.
#[test]
fn a_setting_that_the_organization_holds_is_not_applied() {
    let started = Core::among("suggests-held", 0, |folder| {
        let file = folder.join("policy.json");
        write(&file, &json!({ "updates": { "app": "off" } }));
        vec![("BOITE_POLICY_FILE", file.display().to_string())]
    });
    let Some(core) = started else { return };
    let thread = core.conversation("Help", "/say Hello.");
    let mut window = core.reader();
    window.press("Help");
    window.see("Hello.");
    core.suggests(thread, "autoInstallUpdates", json!(true));
    window.see("The key updates.app in ");
    assert!(!window.is_named(Role::Button, "Apply"), "the core would refuse it");
}

/// The core is slow to hear the first answer, and the card is still there: a second press answers nothing.
#[cfg(unix)]
#[test]
fn a_card_is_answered_once() {
    let Some(core) = Core::paced("suggests-once", 0) else { return };
    let thread = core.conversation("Help", "/say Hello.");
    let mut window = core.reader();
    window.press("Help");
    window.see("Hello.");
    core.suggests(thread, "toolSummaries", json!(true));
    window.see("Apply");
    core.stalled(|| {
        window.click("Refuse");
        window.click("Apply");
    });
    window.see("Refused: Tool summaries (Claude)");
    window.wait();
    assert!(!core.settings().tool_summaries);

    core.suggests(thread, "toolSummaries", json!(true));
    window.see("Apply");
    core.stalled(|| {
        window.click("Apply");
        window.click("Refuse");
    });
    window.see("Applied: Tool summaries (Claude) → On");
    assert!(core.settings().tool_summaries);
}

#[test]
fn the_card_of_a_subagent_says_whose_it_is() {
    let Some(core) = Core::paced("suggests-below", 0) else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn /say Fine. --title Station\nI wait for it");
    let station = || core.threads().into_iter().find(|thread| thread.title == "Station").map(|thread| thread.id);
    let mut window = core.reader();
    window.until("the subagent", |_| station().is_some());
    window.click("Count the bikes");
    core.suggests(station().unwrap(), "toolSummaries", json!(true));
    window.see("Suggested setting");
    window.see("Asked by Station");
    let row = |name: &str| window.harness.get_by_role_and_label(Role::Button, name).rect().center().y;
    let title = window.harness.get_by_label("Suggested setting").rect().center().y;
    assert!(row("Open") < title, "it is over the card");
    assert!((row("Fold the question") - title).abs() < 6.0, "the button is at the end of the title");
}

#[test]
fn a_card_opens_the_page_that_an_agent_points_at() {
    let Some(core) = Core::start("points-at") else { return };
    let thread = core.conversation("Help", "/say Hello.");
    let mut window = core.reader();
    window.press("Help");
    window.see("Hello.");
    let asks = |page: &str, section: &str| {
        core.call::<Request>(json!({ "threadId": thread, "reason": WHY, "page": page, "section": section }));
    };
    asks("accounts", "provider-echo");
    window.see("Providers › Echo");
    window.see("Open Settings");
    let open = window.harness.get_by_role_and_label(Role::Button, "Open Settings").rect();
    window.click("Dismiss");
    // Its card may still be there for a moment.
    window.hit("a second press", |_| Some(open));
    window.see("Dismissed: Providers › Echo");
    assert!(!window.is_named(Role::Button, "Back to conversations"), "a question that is over opens nothing");
    asks("resources", "limits");
    window.see("Look in Settings");
    window.see("Memory and processes › Resource limits");
    window.click("Dismiss");
    window.see("Dismissed: Memory and processes › Resource limits");
    asks("resources", "tasks");
    window.see("Memory and processes › Task manager");
    window.click("Open Settings");
    window.until("its page", |window| window.query_by_role_and_label(Role::TextInput, "CPU cap").is_some());
    window.click("Back to conversations");
    window.see("Settings opened: Memory and processes › ");
    window.gone("Open Settings");
}

/// A device that was let in has some of the pages, and not those of the owner.
#[cfg(unix)]
#[test]
fn a_guest_opens_the_pages_that_they_have() {
    let Some(core) = Core::paced("points-guest", 0) else { return };
    let thread = core.conversation("Help", "/say Hello.");
    let other = core.conversation("Else", "/say Goodbye.");
    core.takes_guests();
    let mut window = core.reader();
    core.call::<Request>(json!({ "threadId": other, "reason": WHY, "page": "keyboard" }));
    core.call::<Request>(json!({ "threadId": thread, "reason": WHY, "page": "appearance" }));
    window.press("Else");
    window.see("This is in the Settings of the computer running Boite.");
    assert!(!window.is_named(Role::Button, "Open Settings"), "they do not have it");
    window.press("Help");
    window.click("Open Settings");
    window.until("its page", |window| window.query_by_role_and_label(Role::Button, "OLED").is_some());
}

#[test]
fn a_setting_of_another_machine_is_applied_there() {
    let Some(other) = Core::paced("suggests-other", 0) else { return };
    let Some(core) = Core::paced("suggests", 0) else { return };
    core.joins(&other);
    core.calls(&other, "Attic");
    let thread = core.conversation("Help", "/say Hello.");
    let mut window = core.reader();
    window.press("Help");
    window.see("Hello.");
    let (key, was) = ("groupThreads", other.settings().group_threads);
    let there = other.call::<api::group::Get>(json!({})).unwrap().own;
    let asked = json!({ "threadId": thread, "reason": WHY, "key": key, "value": !was, "machine": there });
    let asked = serde_json::from_value(asked).unwrap();
    window.until("the other machine", |_| core.runtime.block_on(core.client.call::<Request>(&asked)).is_ok());
    window.see("Conversations from other machines");
    assert!(!window.is_named(Role::Button, "Show in Settings"), "the page is not of that machine");
    window.until("the way there", |window| {
        let apply = window.query_by_role_and_label(Role::Button, "Apply");
        apply.is_some_and(|apply| !apply.accesskit_node().is_disabled())
    });
    window.click("Apply");
    window.until("the setting there", |_| other.settings().group_threads != was);
    assert_eq!(core.settings().group_threads, was);
    window.see("Applied: Conversations from other machines");
}
