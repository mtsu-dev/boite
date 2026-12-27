//! What a person who was never here is shown, what they answer, and what stays put after.

use super::{
    Core, STUCK, Window,
    speed::{frame, left_alone, told},
};
use api::{Empty, accounts, telemetry};
use app::App;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

const SHUT: &str = "Close the tour";
const FIRST: &str = "Boite runs your agents";

/// Nobody opened a window here yet.
fn nobody(folder: &Path) {
    fs::create_dir_all(folder.join("data")).unwrap();
    fs::write(folder.join("data/window.json"), r#"{"habits":{},"toured":0}"#).unwrap();
}

impl Core {
    /// What the window keeps once it is as `done` says: it writes at the end of a frame.
    pub(super) fn keeps(&self, done: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let kept = fs::read(self.folder.join("data/window.json")).unwrap();
            let kept: Value = serde_json::from_slice(&kept).unwrap_or_default();
            if done(&kept) {
                return kept;
            }
            assert!(start.elapsed() < STUCK, "never kept, in {kept:#}");
            std::thread::yield_now();
        }
    }
}

impl Window<'_> {
    /// Whether the box has the keyboard.
    pub(super) fn at_the_box(&mut self) {
        let held =
            |window: &Harness<App>| window.query_by(|node| node.is_focused()).map(|node| node.accesskit_node().role());
        self.until("the keyboard in the box", |window| held(window) == Some(Role::MultilineTextInput));
    }
}

#[test]
fn a_first_time_begins_calm_and_takes_the_tour_once() {
    let first = |folder: &Path| {
        nobody(folder);
        Vec::new()
    };
    let Some(core) = Core::among("tour", 0, first) else { return };
    let mut window = core.window();
    window.see(FIRST);
    for name in ["Language", "Theme"] {
        window.see(name);
        let place = window.harness.get_by_role_and_label(Role::Label, name).rect();
        assert!(place.height() < 30.0, "{name} takes more than one line: {place}");
    }
    let kept = core.keeps(|kept| kept["habits"]["settled"] == true);
    assert_eq!(
        (&kept["habits"]["start"], &kept["habits"]["hidden"]),
        (&json!("drafts"), &json!(["terminal", "trace"]))
    );
    window.click("Next");
    window.press("I'm a developer");
    let kept = core.keeps(|kept| kept["habits"]["profile"] == "developer");
    assert_eq!(
        (&kept["habits"]["start"], &kept["habits"]["panel"], &kept["habits"]["hidden"]),
        (&json!("project"), &json!("changes"), &json!([]))
    );
    window.press("Go to step 6");
    window.click("Let's Boite");
    window.gone(SHUT);
    core.keeps(|kept| kept["toured"] == 8);
    drop(window);
    // It does not come back by itself, and it is in the search and in the settings.
    let mut window = core.window();
    window.see("Start a conversation");
    window.wait();
    assert!(window.harness.query_by_label(SHUT).is_none());
    window.key(Modifiers::COMMAND, Key::K);
    window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.get_by_role(Role::TextInput).type_text("Show the tour again");
    window.harness.step();
    window.press("Show the tour again");
    window.see(FIRST);
    window.key(Modifiers::NONE, Key::Escape);
    window.gone(SHUT);
    window.at_the_box();
    window.click("Settings");
    window.click("General");
    window.click("Replay the tour");
    window.see(FIRST);
    window.gone("Back to conversations");
}

#[test]
fn a_person_without_an_agent_is_led_to_one() {
    let first = |folder: &Path| {
        nobody(folder);
        Vec::new()
    };
    let Some(core) = Core::among("agentless", 0, first) else { return };
    core.runtime.block_on(async {
        for account in core.client.call::<accounts::List>(&Empty {}).await.unwrap() {
            let named = serde_json::from_value(json!({ "accountId": account.id })).unwrap();
            core.client.call::<accounts::Remove>(&named).await.unwrap();
        }
    });
    let mut window = core.window();
    window.see("Connect an agent you already use");
    // The tour waits for somebody to write to.
    window.wait();
    assert!(window.harness.query_by_label(SHUT).is_none());
    window.click("Other agents");
    window.see("Back to conversations");
}

#[test]
fn a_person_puts_a_button_away() {
    let Some(core) = Core::paced("buttons", 0) else { return };
    core.rests(core.conversation("Sort them", "Said"));
    let mut window = core.window();
    window.click("Sort them");
    window.until("the button", |window| window.query_by_role_and_label(Role::Button, "Add a project").is_some());
    window.click("Settings");
    window.click("Appearance");
    let pill = |window: &mut Window, name: &str| {
        window.until(name, |window| window.query_all_by_role_and_label(Role::Button, name).last().is_some());
        // The page is longer than the window.
        window.harness.query_all_by_role_and_label(Role::Button, name).last().unwrap().scroll_to_me();
        window.harness.run_steps(4);
        window.press(name);
    };
    pill(&mut window, "Add a project");
    core.keeps(|kept| kept["habits"]["hidden"] == json!(["addProject"]));
    window.click("Back to conversations");
    window.gone("Back to conversations");
    assert!(window.harness.query_by_role_and_label(Role::Button, "Add a project").is_none());
}

#[test]
fn a_person_says_once_what_is_counted() {
    // Nobody listens there, and nothing is sent before the answer.
    let relay = |_: &Path| vec![("BOITE_TELEMETRY_URL", "http://127.0.0.1:9".to_string())];
    let Some(core) = Core::among("counted", 0, relay) else { return };
    core.rests(core.conversation("Count", "Said before"));
    let mut window = core.window();
    window.click("Count");
    window.see("Said before");
    window.ask("Said now");
    window.see("Help improve Boite?");
    let state = || core.runtime.block_on(core.client.call::<telemetry::Get>(&Empty {})).unwrap();
    assert!(state().undecided);
    window.click("No analytics");
    window.gone("Help improve Boite?");
    assert!(!state().undecided && state().mode == telemetry::Mode::Off);
}

/// The tour from its first step to its last and back, the box while names are looked for, and 20 s left alone with both.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_tour() {
    let first = |folder: &Path| {
        nobody(folder);
        Vec::new()
    };
    let Some(core) = Core::among("speed-tour", 0, first) else { return };
    fs::create_dir_all(core.folder.join("site/src")).unwrap();
    (0..500).for_each(|nth| fs::write(core.folder.join(format!("site/src/station{nth}.rs")), "").unwrap());
    core.rests(core.conversation("Beside it", "Said"));
    let mut window = core.window();
    window.see(FIRST);
    window.click("Beside it");
    window.see("Worked for");
    let mut taken = Vec::new();
    for name in ["Next", "Back"].into_iter().cycle().take(8).flat_map(|name| [name; 5]) {
        // The window has a button to go back as well, above.
        let named = window.harness.query_all_by_role_and_label(Role::Button, name);
        named.max_by_key(|button| button.rect().top() as i32).unwrap().click();
        (0..20).for_each(|_| frame(&mut window, &mut taken));
    }
    told("the tour", taken);
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    let mut taken = Vec::new();
    for letter in "@station1 @stati @src and what it says ".chars().cycle().take(200) {
        window.harness.get_by_role(Role::MultilineTextInput).type_text(&letter.to_string());
        (0..3).for_each(|_| frame(&mut window, &mut taken));
    }
    told("looking for a file", taken);
    window.wait();
    left_alone(&mut window, Duration::from_secs(20));
}
