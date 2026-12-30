//! What the card of a project says and folds, and how its list follows the conversation on screen.

use super::{Core, Window};
use api::{
    projects::{AddCategory, Categories},
    threads,
};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit::Role, pos2, vec2};
use egui_kittest::{
    Harness,
    kittest::{By, NodeT, Queryable},
};
use serde_json::json;
use std::fs;

impl Window<'_> {
    /// How many rows of the list begin so.
    fn rows_of(&self, name: &str) -> usize {
        self.harness.query_all(By::new().role(Role::Button).label_contains(name)).count()
    }

    /// Whether the list has a button with this name: the page beside it may have one too.
    fn lists(&self, name: &str) -> bool {
        self.harness.query_all_by_role_and_label(Role::Button, name).any(|button| button.rect().left() < 200.0)
    }

    fn lets(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..20 {
            if done(self) {
                return;
            }
            self.wait();
        }
        panic!("never seen: {what}, in {:#?}", self.harness.root());
    }
}

/// What a person keeps on this computer, written before the window opens.
pub(super) fn keeps(name: &str, kept: &str) -> Option<Core> {
    Core::among(name, 0, |folder| {
        fs::create_dir(folder.join("data")).unwrap();
        fs::write(folder.join("data/window.json"), kept).unwrap();
        Vec::new()
    })
}

#[test]
fn a_folded_project_still_says_what_it_has() {
    let Some(core) = Core::paced("card-folds", 0) else { return };
    core.rests(core.conversation("Paint the shed", "Hello"));
    core.conversation("Clean the cache", "/allow rm -rf target/tmp");
    let mut window = core.window();
    window.see("site: 1 need you");
    // Open, its rows are what says how many it has.
    window.see("Paint the shed");
    assert!(window.harness.query_by_label("2 conversations").is_none());
    let project = |window: &Harness<App>| {
        let named = window.query_all_by_role_and_label(Role::Button, "site").map(|button| button.rect());
        named.min_by(|one, other| one.left().total_cmp(&other.left()))
    };
    window.hit("site", project);
    window.see("2 conversations");
    window.see("site: 1 need you");
    window.gone("Paint the shed");
    window.hit("site", project);
    window.see("Paint the shed");
    window.gone("2 conversations");
}

#[test]
fn a_long_project_shows_its_first_rows_and_the_rest_on_demand() {
    let Some(core) = Core::paced("card-long", 0) else { return };
    core.quiet("Garden", 7);
    let mut window = core.window();
    window.see("Show 4 more");
    assert_eq!(window.rows_of("Garden "), 3);
    window.click("Show 4 more");
    window.see("Show less");
    assert_eq!(window.rows_of("Garden "), 7);
    window.click("Show less");
    window.see("Show 4 more");
    assert_eq!(window.rows_of("Garden "), 3);
}

#[test]
fn a_conversation_that_is_opened_comes_in_view_and_its_project_stays_over_it() {
    // Those at rest stay where they are, so the one that is opened does not come to the top by itself.
    let kept = r#"{ "display": { "own_order": true, "group_idle": false } }"#;
    let Some(core) = keeps("card-view", kept) else { return };
    // Names that a search does not take for one another.
    let names =
        ["Alder", "Birch", "Cedar", "Elm", "Fig", "Hazel", "Juniper", "Maple", "Oak", "Pine", "Rowan", "Willow"];
    names.iter().for_each(|name| core.quiet(name, 3));
    let mut window = core.window();
    window.see("Willow 0");
    // The last of the list is out of sight, and not drawn.
    window.wait();
    let hidden = names.iter().map(|name| format!("{name} 1")).find(|name| !window.lists(name));
    let hidden = hidden.expect("one that is out of sight");
    window.seek(&hidden);
    window.wait();
    window.key(Modifiers::NONE, Key::Enter);
    window.lets("its row", |window| window.lists(&hidden));
    let head = window.height_of(hidden.strip_suffix(" 1").unwrap());
    assert!(head < window.height_of(&hidden), "the head of its project is not over it");
    // The list stays where a person takes it from there.
    window.harness.event(Event::PointerMoved(pos2(150.0, 400.0)));
    let (unit, phase) = (egui::MouseWheelUnit::Point, egui::TouchPhase::Move);
    let (source, modifiers) = (egui::MouseWheelSource::Wheel, Modifiers::NONE);
    for way in [-9000.0, 9000.0] {
        window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, way), phase, source, modifiers });
        window.wait();
    }
    assert!(!window.lists(&hidden), "it was pulled back");
}

#[test]
fn a_conversation_that_is_opened_comes_in_view_under_its_mochi() {
    let kept = r#"{ "display": { "own_order": true, "group_idle": false } }"#;
    let Some(core) = keeps("card-mochi", kept) else { return };
    let basil = core.mochi("Basil", None);
    core.mochis_rest();
    ["Alder", "Birch", "Cedar", "Elm", "Fig", "Hazel", "Juniper", "Maple"].iter().for_each(|name| core.quiet(name, 3));
    core.puts_on_desk(basil, core.titled("Fig 1").id, true);
    let mut window = core.window();
    window.press("Basil: 1 conversation");
    window.lets("its row under the mochi", |window| window.lists("Fig 1"));
    // The mochi goes out of sight, and is not drawn.
    window.harness.event(Event::PointerMoved(pos2(150.0, 400.0)));
    let (unit, phase) = (egui::MouseWheelUnit::Point, egui::TouchPhase::Move);
    let (source, modifiers) = (egui::MouseWheelSource::Wheel, Modifiers::NONE);
    window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, -9000.0), phase, source, modifiers });
    window.lets("the end of the list", |window| !window.lists("Basil: 1 conversation"));
    window.seek("Fig 1");
    window.wait();
    window.key(Modifiers::NONE, Key::Enter);
    window.lets("the mochi that has it", |window| window.lists("Basil: 1 conversation") && window.lists("Fig 1"));
}

#[test]
fn projects_at_work_are_a_part_of_their_own() {
    let kept = r#"{ "display": { "group_working": true } }"#;
    let Some(core) = keeps("card-busy", kept) else { return };
    core.conversation("Takes an hour", "/slow 60000\nThis takes an hour");
    core.quiet("Garden", 1);
    let mut window = core.window();
    window.see("Garden 0");
    window.lets("its card", |window| window.lists("site"));
    window.click("Working · 1");
    window.lets("the part folded", |window| !window.lists("site") && window.lists("Garden"));
    window.click("Working · 1");
    window.lets("its card again", |window| window.lists("site"));
}

#[test]
fn a_conversation_that_goes_to_work_stays_in_the_list() {
    let kept = r#"{ "display": { "group_working": true } }"#;
    let Some(core) = keeps("card-works", kept) else { return };
    core.quiet("Garden", 2);
    // A name that a person gave, which the agent leaves.
    let named = core.titled("Garden 0").id;
    core.call::<threads::Update>(json!({ "threadId": named, "title": "Garden 0" }));
    let mut window = core.window();
    window.click("Garden 0");
    window.write("/slow 60000\nThis takes an hour");
    window.see("Stop");
    window.wait();
    assert!(window.lists("Garden 0"), "the one on screen went into the part of those at work");
    window.click("Garden 1");
    window.wait();
    assert!(window.lists("Garden 0"), "it folded because the person went to another one");
    // It folds with the part of those at work.
    window.click("Garden: 1 working");
    window.wait();
    window.click("Garden: 1 working");
    window.lets("the part folded with it", |window| !window.lists("Garden 0"));
    // What a person opens stays so, in the next window too.
    window.click("Garden: 1 working");
    window.lets("the part of those at work", |window| window.lists("Garden 0"));
    window.wait();
    drop(window);
    let mut window = core.window();
    window.see("Garden 1");
    window.lets("the same part", |window| window.lists("Garden 0"));
    window.click("Garden: 1 working");
    window.lets("the part folded", |window| !window.lists("Garden 0"));
}

#[test]
fn a_category_goes_where_it_is_dropped_and_has_its_menu_under_the_right_button() {
    let kept = r#"{ "display": { "own_order": true }, "experiments": ["categories"] }"#;
    let Some(core) = keeps("card-sorts", kept) else { return };
    core.quiet("Garden", 1);
    for name in ["Home", "Work"] {
        core.call::<AddCategory>(json!({ "name": name }));
    }
    let order = || core.call::<Categories>(json!({})).into_iter().map(|one| one.name).collect::<Vec<_>>();
    let mut window = core.window();
    window.see("Work");
    window.wait();
    let place = |window: &Window, name: &str| window.harness.get_by_role_and_label(Role::Button, name).rect().center();
    let (from, to) = (place(&window, "Work"), place(&window, "Home") - vec2(0.0, 12.0));
    let press = |pos: Pos2, button, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
    let way = (0..=8).map(|step| Event::PointerMoved(from.lerp(to, step as f32 / 8.0)));
    let main = PointerButton::Primary;
    let events = [Event::PointerMoved(from), press(from, main, true)].into_iter().chain(way);
    for event in events.chain([Event::PointerMoved(to), press(to, main, false)]) {
        window.harness.event(event);
        window.harness.step();
    }
    window.lets("the new order", |_| order() == ["Work", "Home"]);
    window.lets("the same on screen", |window| place(window, "Work").y < place(window, "Home").y);
    let at = place(&window, "Home");
    for event in
        [Event::PointerMoved(at), press(at, PointerButton::Secondary, true), press(at, PointerButton::Secondary, false)]
    {
        window.harness.event(event);
        window.harness.step();
    }
    window.click("Move category up");
    window.lets("the first order", |_| order() == ["Home", "Work"]);
}

#[test]
fn a_row_stays_under_its_menu_which_has_the_most_used_first() {
    let Some(core) = Core::paced("card-menu", 0) else { return };
    core.quiet("Garden", 1);
    core.conversation("Takes an hour", "/slow 60000\nThis takes an hour");
    let mut window = core.window();
    window.see("Garden 0");
    window.wait();
    window.menu("Garden 0");
    let lines = [
        "Open",
        "Open in a new tab",
        "Rename",
        "Regenerate title",
        "Pin",
        "Copy conversation ID",
        "Copy conversation link",
        "Hide until later",
        "Mark done",
        "Archive",
        "Delete",
    ];
    window.see("Regenerate title");
    let tops = lines.map(|name| {
        let found = window.harness.query_all_by_role_and_label(Role::Button, name);
        // The row has buttons of the same names, over the menu.
        found.map(|line| line.rect().top()).fold(f32::NEG_INFINITY, f32::max)
    });
    assert!(tops.is_sorted() && tops[0] > 0.0, "{lines:?} are at {tops:?}");
    // The pointer is in the menu, and what the menu is about still shows its buttons.
    window.harness.event(Event::PointerMoved(pos2(300.0, tops[10] + 10.0)));
    window.harness.run_steps(3);
    window.see("Conversation actions");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Regenerate title");
    // One at work cannot be done yet, and says so.
    window.menu("Takes an hour");
    window.see("Regenerate title");
    let done = window.harness.get_by_role_and_label(Role::Button, "Mark done");
    assert!(done.accesskit_node().is_disabled());
}

#[test]
fn the_menu_of_the_list_stays_open_while_a_person_chooses() {
    let Some(core) = Core::paced("list-menu", 0) else { return };
    core.quiet("Garden", 2);
    let mut window = core.window();
    window.see("Garden 1");
    window.click("Display options");
    let lines = [
        "Projects",
        "Recent",
        "Last activity",
        "Custom order",
        "Working conversations",
        "Done conversations",
        "Inactive projects",
        "Archived conversations",
        "Add a project",
    ];
    window.see("Custom order");
    let tops = lines.map(|name| {
        // The bar over the list has a button of the same name.
        let found = window.harness.query_all_by_label(name);
        found.map(|line| line.rect().top()).fold(f32::NEG_INFINITY, f32::max)
    });
    assert!(tops.is_sorted() && tops[0] > 0.0, "{lines:?} are at {tops:?}");
    window.tick("Done conversations");
    window.tick("Recent");
    window.gone("Custom order");
    window.see("All projects");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("All projects");
    // All of one day: each says its own time, and no line says the day.
    window.see("Garden 1");
    window.gone("Today");
}
