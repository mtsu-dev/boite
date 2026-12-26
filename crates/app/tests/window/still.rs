//! What a person presses is what they saw: nothing moves under the pointer, and nothing acts before it was asked.

use super::{Core, Window};
use api::{moves, permissions, projects, threads};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;

impl Core {
    fn shop(&self) -> projects::Project {
        self.quiet("Shop", 0);
        self.call::<projects::List>(json!({})).into_iter().find(|project| project.name == "Shop").unwrap()
    }

    fn row(&self, title: &str) -> threads::Thread {
        let params = json!({ "includeArchived": true });
        let all = self.call::<threads::List>(params).read().unwrap();
        all.into_iter().find(|thread| thread.title == title).unwrap()
    }

    /// Whether a command waits for a person.
    fn waits(&self, command: &str) -> bool {
        let asked = self.call::<permissions::List>(json!({}));
        asked.iter().any(|asked| asked.input["command"] == command)
    }
}

impl Window<'_> {
    fn finger(&mut self, pos: Pos2, pressed: bool) {
        let (button, modifiers) = (PointerButton::Primary, self.harness.input().modifiers);
        self.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        self.harness.run_steps(2);
    }

    /// Presses a button as a hand does: some frames pass before it lets go.
    fn slowly(&mut self, name: &str) {
        self.until(name, |window| window.query_by_role_and_label(Role::Button, name).is_some());
        let at = self.harness.get_by_role_and_label(Role::Button, name).rect().center();
        self.harness.event(Event::PointerMoved(at));
        self.harness.run_steps(2);
        self.finger(at, true);
        self.finger(at, false);
    }

    /// Points at a row while Shift is held.
    fn shifted(&mut self, row: &str) {
        self.hover(row);
        self.harness.event(Event::ModifiersChanged(Modifiers::SHIFT));
        self.harness.run_steps(2);
    }

    fn settles(&mut self, what: &str, done: impl Fn() -> bool) {
        for _ in 0..20 {
            if done() {
                return;
            }
            self.wait();
        }
        panic!("the core never had {what}, in {:#?}", self.harness.root());
    }
}

#[test]
fn a_person_says_what_becomes_of_the_work_before_a_conversation_moves() {
    let Some(core) = Core::paced("still-moves", 0) else { return };
    let id = core.conversation("Bake", "/leave 600000 the oven\nIt is on");
    core.rests(id);
    let shop = core.shop().id;
    let home = core.row("Bake").project_id;
    let mut window = core.window();
    window.menu("Bake");
    window.click("Move to a project");
    window.click("Shop");
    window.see("Work still running in the background");
    window.click("Keep them");
    window.settles("it in the shop", || core.row("Bake").project_id == Some(shop));
    assert!(core.row("Bake").background_work.is_some(), "the oven went out");
    window.menu("Bake");
    window.click("Move to a project");
    window.click("site");
    window.click("Stop it");
    window.settles("it at home", || core.row("Bake").project_id == home);
    assert!(core.row("Bake").background_work.is_none(), "the oven is still on");
    // One at work is asked about too, and stays when the person thinks again.
    core.conversation("Knead", "/slow 60000\nThis takes an hour");
    window.menu("Knead");
    window.click("Move to a project");
    window.click("Shop");
    window.see("Move when this turn ends");
    window.click("Cancel");
    window.gone("Move after this turn");
    window.wait();
    assert_eq!((core.row("Knead").project_id, core.row("Knead").pending_move), (home, None::<moves::PendingMove>));
}

#[test]
fn the_conversation_archived_last_opens_again_in_a_new_window() {
    let Some(core) = Core::paced("still-reopen", 0) else { return };
    core.quiet("Garden", 3);
    for title in ["Garden 0", "Garden 1"] {
        core.call::<threads::Archive>(json!({ "threadId": core.row(title).id }));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let mut window = core.window();
    window.see("Garden 2");
    for title in ["Garden 1", "Garden 0"] {
        window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::T);
        window.see(title);
        window.settles("it back", || !core.row(title).archived);
    }
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::T);
    window.see("No archived conversation to reopen.");
}

#[test]
fn a_command_that_is_cut_is_read_before_it_is_allowed() {
    let Some(core) = Core::paced("still-long", 0) else { return };
    core.conversation("In front", "Hello");
    // Shorter than what was thought to fit, and longer than the lines there are.
    let words = vec!["x".repeat(48); 9].join(" ");
    core.conversation("Long", &format!("/allow {words}"));
    let mut window = core.window();
    window.click("Activity, Needs you: 1");
    window.see("Review");
    let allows = |window: &Harness<App>| window.query_by_role_and_label(Role::Button, "Allow once").is_some();
    assert!(!allows(&window.harness), "it is allowed on what is cut");
    window.click("Review");
    window.until("its card", allows);
}

#[test]
fn a_press_on_one_request_never_answers_the_next() {
    let Some(core) = Core::paced("still-next", 0) else { return };
    core.conversation("In front", "Hello");
    core.conversation("Clean", "/allow sweep\n/allow burn");
    let mut window = core.window();
    window.click("Activity, Needs you: 1");
    let allow = |window: &Harness<App>| window.query_by_role_and_label(Role::Button, "Allow once").map(|one| one.rect());
    let says = |text: &'static str| move |window: &Harness<App>| window.query_by_label(text).is_some();
    window.until("the first", says("Run sweep"));
    window.until("its answer", |window| allow(window).is_some());
    window.wait();
    let at = allow(&window.harness).unwrap().center();
    window.harness.event(Event::PointerMoved(at));
    window.harness.run_steps(2);
    window.finger(at, true);
    // Another device answers it meanwhile, and the next one has the same place.
    let asked = core.call::<permissions::List>(json!({}));
    core.call::<permissions::Answer>(json!({ "requestId": asked[0].id, "decision": "allow" }));
    window.until("the next", says("Run burn"));
    assert!(allow(&window.harness).is_some_and(|place| place.contains(at)), "it does not stand there");
    window.finger(at, false);
    window.wait();
    assert!(core.waits("burn"), "what nobody had read was allowed");
    window.slowly("Allow once");
    window.settles("the answer", || !core.waits("burn"));
}

#[test]
fn what_waits_for_a_person_stays_under_the_pointer() {
    let Some(core) = Core::paced("still-places", 0) else { return };
    core.conversation("In front", "Hello");
    for (title, command) in [("First", "sweep"), ("Second", "burn"), ("Third", "wash")] {
        core.conversation(title, &format!("/allow {command}"));
        while !core.waits(command) {
            std::thread::yield_now();
        }
    }
    let mut window = core.window();
    window.click("Activity, Needs you: 3");
    window.until("the three", |window| window.query_all_by_label("Allow once").count() == 3);
    window.wait();
    let places = |window: &Harness<App>| {
        let mut all: Vec<_> = window.query_all_by_label("Allow once").map(|one| one.rect()).collect();
        all.sort_by(|a, b| a.top().total_cmp(&b.top()));
        all
    };
    let before = places(&window.harness);
    window.harness.event(Event::PointerMoved(before[1].center()));
    window.harness.run_steps(2);
    // The one on top is answered elsewhere: the others wait for the pointer to go.
    let asked = core.call::<permissions::List>(json!({}));
    let top = asked.iter().find(|asked| asked.input["command"] == "wash").unwrap();
    core.call::<permissions::Answer>(json!({ "requestId": top.id, "decision": "allow" }));
    window.until("the end of one", |window| window.query_all_by_label("Allow once").count() == 2);
    window.wait();
    assert_eq!(places(&window.harness), before[1..], "they moved under the pointer");
    window.harness.event(Event::PointerMoved(egui::pos2(100.0, 5.0)));
    window.until("the room taken", |window| places(window)[0].top() < before[1].top());
}

#[test]
fn every_button_of_a_row_takes_a_slow_press() {
    let Some(core) = Core::paced("still-shift", 0) else { return };
    core.quiet("Garden", 3);
    let mut window = core.window();
    window.see("Garden 2");
    window.wait();
    window.shifted("Garden 0");
    window.slowly("Copy conversation link");
    window.shifted("Garden 1");
    window.slowly("Hide until later");
    window.slowly("In an hour");
    window.settles("it put off", || core.row("Garden 1").snoozed_until.is_some());
    window.shifted("Garden 0");
    window.slowly("Archive");
    window.settles("it archived", || core.row("Garden 0").archived);
    window.harness.event(Event::ModifiersChanged(Modifiers::NONE));
    window.hover("Garden 2");
    window.slowly("Conversation actions");
    window.see("Regenerate title");
    window.key(Modifiers::NONE, Key::Escape);
    window.hover("Garden 2");
    window.slowly("Mark done");
    window.settles("it done", || core.row("Garden 2").done_at.is_some());
}

#[test]
fn enter_opens_the_line_that_was_chosen() {
    let Some(core) = Core::paced("still-search", 0) else { return };
    core.quiet("Garden", 4);
    let mut window = core.window();
    window.see("Garden 3");
    window.key(Modifiers::COMMAND, Key::K);
    window.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.run_steps(2);
    // The list has them too, at the left.
    let lines = |window: &Harness<App>| {
        let names = (0..4).map(|nth| format!("Garden {nth}"));
        let line = |name: String| {
            let all = window.query_all_by_role_and_label(Role::Button, &name).map(|one| one.rect());
            let there = all.filter(|place| place.left() > 300.0).map(|place| place.top());
            there.last().map(|top| (top, name.clone()))
        };
        let mut lines: Vec<_> = names.filter_map(line).collect();
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        lines.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
    };
    window.until("the lines", |window| lines(window).len() == 4);
    let before = lines(&window.harness);
    window.key(Modifiers::NONE, Key::ArrowDown);
    // The last one begins to work, and goes above.
    let last = core.row(&before[3]).id;
    core.call::<api::turns::Start>(json!({ "threadId": last, "prompt": "/slow 60000\nThis takes an hour" }));
    window.until("another order", |window| lines(window).first() == Some(&before[3]));
    window.key(Modifiers::NONE, Key::Enter);
    // Its row and the title of the page.
    window.until("the one that was chosen", |window| window.query_all_by_label_contains(&before[1]).count() > 1);
}

#[test]
fn a_menu_stays_after_a_copy_of_before() {
    let Some(core) = Core::paced("still-copy", 0) else { return };
    core.quiet("Garden", 1);
    let mut window = core.window();
    window.see("Garden 0");
    window.menu("Garden 0");
    window.click("Copy conversation ID");
    window.see("Copied");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Copied");
    window.wait();
    window.wait();
    window.menu("Garden 0");
    window.harness.run_steps(5);
    window.see("Copy conversation ID");
}

#[test]
fn a_filter_on_a_project_that_is_gone_filters_nothing() {
    let Some(core) = Core::paced("still-filter", 0) else { return };
    core.quiet("Garden", 1);
    core.quiet("Kitchen", 1);
    let mut window = core.window();
    window.see("Kitchen 0");
    window.click("Display options");
    window.tick("Recent");
    window.click("Display options");
    window.click("All projects");
    window.tick("Garden");
    window.key(Modifiers::NONE, Key::Escape);
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Kitchen 0");
    let garden = core.row("Garden 0").project_id;
    core.call::<projects::Remove>(json!({ "projectId": garden }));
    window.see("Kitchen 0");
}
