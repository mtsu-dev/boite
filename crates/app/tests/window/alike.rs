//! The window has the measures of the web interface: those a browser gives are written here as it gave them.

use super::{Core, Window, settings::write};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use serde_json::json;

#[test]
fn the_settings_have_the_measures_of_the_web_interface() {
    let Some(core) = Core::start("alike") else { return };
    let mut window = core.window();
    window.page("General");
    window.until("the switches", |window| {
        window.query_by_role_and_label(Role::Switch, "Group inactive projects").is_some()
    });
    let place = |name: &str| window.harness.get_by_role_and_label(Role::Button, name).rect();
    let (voice, keys, own) = (place("Voice"), place("Keyboard"), place("Browser"));
    assert_eq!((voice.height(), voice.top() - keys.top()), (34.0, 35.0), "the pages stand a point apart");
    assert!((own.top() - place("Usage").top() - 73.5).abs() < 1.0, "a family begins: {own:?}");
    let middle = |name: &str| window.harness.get_by_role_and_label(Role::Switch, name).rect().center().y;
    let apart = middle("Group inactive projects") - middle("Group working conversations");
    assert!((apart - 72.5).abs() < 0.6, "a line and what it is for: {apart}");
    // A card is a step over the page: no line is around it.
    let shapes = &window.harness.output().shapes;
    let card = |shape: &egui::Shape| match shape {
        egui::Shape::Rect(card) => (card.rect.width() > 500.0 && card.corner_radius.nw == 12).then_some(card.stroke),
        _ => None,
    };
    let inside = |rect: egui::Rect| rect.left() > voice.right() + 20.0;
    let cards: Vec<_> = shapes
        .iter()
        .filter(|one| inside(one.shape.visual_bounding_rect()))
        .filter_map(|one| card(&one.shape))
        .collect();
    assert!(!cards.is_empty() && cards.iter().all(|line| line.width == 0.0), "{cards:?}");
}

#[test]
fn the_first_page_goes_in_the_order_of_the_web_interface() {
    let Some(core) = Core::start("alike-order") else { return };
    let mut window = core.window();
    window.page("General");
    window.until("the switches", |window| {
        window.query_by_role_and_label(Role::Switch, "Group inactive projects").is_some()
    });
    let top = |name: &str| window.harness.get_by_role_and_label(Role::Label, name).rect().top();
    let order = ["Conversation list", "In the conversation", "Notifications", "Agent replies", "Workspace"].map(top);
    assert!(order.is_sorted(), "{order:?}");
    // What a switch does is written under its name: nobody has to find it behind a sign.
    window.see("Each edit shows its diff open, without a click");
    window.see("Agents keep working while their question waits for you");
}

#[test]
fn the_shortcuts_have_the_height_of_the_other_settings() {
    let Some(core) = Core::start("alike-keys") else { return };
    let mut window = core.window();
    window.page("Keyboard");
    window.until("the shortcuts", |window| {
        window.query_all_by_role_and_label(Role::Button, "Add another shortcut").count() > 1
    });
    let mut adds = window.harness.get_all_by_role_and_label(Role::Button, "Add another shortcut");
    let mut middle = || adds.next().expect("a shortcut").rect().center().y;
    let first = middle();
    assert!((middle() - first - 64.0).abs() < 0.6);
}

#[test]
fn the_button_over_the_list_says_its_word_and_a_count_its_files() {
    let Some(core) = Core::start("alike-words") else { return };
    let id = core.conversation("What changed", "Look at it");
    core.rests(id);
    core.says(id, "/show diff\nIt is done.");
    core.rests(id);
    let mut window = core.window();
    window.click("What changed");
    window.until("the count of the files", |window| window.query_all_by_label_contains("1 file,").next().is_some());
    let button = |window: &Window| window.harness.get_by_role_and_label(Role::Button, "Display options").rect();
    assert_eq!(
        button(&window).size(),
        egui::vec2(32.0, 32.0),
        "a list that was not pulled has room for the sign alone"
    );
    drop(window);
    write(&core.folder.join("data/window.json"), &json!({ "toured": 8, "habits": { "settled": true }, "wide": 440.0 }));
    let mut window = core.window();
    window.see("What changed");
    let button = button(&window);
    assert!((button.width() - 67.5).abs() < 2.0 && button.height() == 32.0, "a sign and its word: {button:?}");
}

#[test]
fn what_a_conversation_waits_for_is_in_a_frame() {
    let Some(core) = Core::paced("alike-waits", 60) else { return };
    let slow = "/run boite delegate spawn [sleep:60000] Counted. --title Station\nI wait for it";
    core.conversation("Count the bikes", slow);
    let mut window = core.window();
    window.click("Count the bikes");
    window.see("Waiting on 1 subagent");
    // The frame is a button that has for name all it says. The one that opens the panel stands apart, at the right.
    let framed = window.harness.get_by_label_contains("Waiting on 1 subagent.").rect();
    let sees = window.harness.get_by_role_and_label(Role::Button, "View subagents").rect();
    assert!((framed.height() - 28.0).abs() < 0.6, "{framed:?}");
    assert!(framed.right() < sees.left(), "{framed:?} {sees:?}");
}

#[test]
fn the_list_ends_a_little_over_its_foot() {
    let Some(core) = Core::start("alike-foot") else { return };
    core.conversation("Count the bikes", "Look at it");
    let mut window = core.window();
    window.see("Count the bikes");
    let foot = window.harness.get_by_role_and_label(Role::Button, "Settings").rect();
    let mut ends = window.harness.output().shapes.iter().map(|one| one.clip_rect.bottom());
    assert!(ends.any(|end| (end - (foot.top() - 8.0)).abs() < 0.1), "a cut line is right over the foot");
}

#[test]
fn an_experiment_says_which_builds_have_it() {
    let Some(core) = Core::start("alike-stage") else { return };
    let mut window = core.window();
    window.page("Experiments");
    window.until("the switches", |window| window.query_by_role_and_label(Role::Switch, "Design canvas").is_some());
    let name = window.harness.get_by_role_and_label(Role::Label, "Design canvas").rect();
    let mut stages = window.harness.get_all_by_role_and_label(Role::Label, "Nightly").map(|one| one.rect());
    let beside = |stage: egui::Rect| stage.left() > name.right() && (stage.center().y - name.center().y).abs() < 1.5;
    assert!(stages.any(beside), "beside its name: {name:?}");
}

#[test]
fn a_subagent_asks_under_a_line_of_its_own() {
    let Some(core) = Core::paced("alike-asks", 0) else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn /ask now? --title Station\nI wait for it");
    let mut window = core.window();
    window.click("Count the bikes");
    window.see("Asked by Station");
    let open = window.harness.get_by_role_and_label(Role::Button, "Open").rect();
    let fold = window.harness.get_by_role_and_label(Role::Button, "Fold the question").rect();
    let apart = fold.center().y - open.center().y;
    assert!(open.height() == 26.0 && (apart - 39.0).abs() < 0.6, "over the question: {open:?} {fold:?}");
}

#[test]
fn the_choices_of_the_look_have_the_measures_of_the_web_interface() {
    let Some(core) = Core::start("alike-looks") else { return };
    let mut window = core.window();
    window.page("Appearance");
    window.until("the palettes", |window| window.query_by_role_and_label(Role::Button, "OLED").is_some());
    // The same word with a sign of 12 before it, and 6 between them.
    let wide: Vec<_> =
        window.harness.get_all_by_role_and_label(Role::RadioButton, "System").map(|one| one.rect().width()).collect();
    let (least, most) = wide.iter().fold((f32::MAX, 0.0_f32), |(least, most), one| (least.min(*one), most.max(*one)));
    assert!((most - least - 18.0).abs() < 0.1, "{wide:?}");
    // The picture of a palette: how things stand, and the button of its box, against its accent.
    let tile = window.harness.get_by_role_and_label(Role::Button, "OLED").rect();
    let shapes = &window.harness.output().shapes;
    let circle = |shape: &egui::Shape| match shape {
        egui::Shape::Circle(round) if tile.contains(round.center) => Some(round.radius),
        _ => None,
    };
    let mut rounds: Vec<_> = shapes.iter().filter_map(|one| circle(&one.shape)).collect();
    rounds.sort_by(f32::total_cmp);
    let &[state, _, _, accent, button] = &rounds[..] else { panic!("{rounds:?}") };
    let shares = (state / accent, button / accent);
    assert!((shares.0 - 5.5 / 7.0).abs() < 0.01 && (shares.1 - 10.0 / 7.0).abs() < 0.01, "{shares:?}");
}
