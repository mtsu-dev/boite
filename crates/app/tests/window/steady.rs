//! What goes on by itself while a person is over the list moves nothing under the pointer: a turn that ends or begins,
//! a mochi that comes. What is in sight of a list that was scrolled stays there too.

use super::{
    Core, STUCK, Window,
    cards::keeps,
    clicks::{SORTED, places},
};
use api::{ThreadId, accounts, mochis::Open, projects, threads, turns};
use app::App;
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Rect, TouchPhase, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;
use std::time::Instant;

const HOUR: &str = "/slow 60000\nThis takes an hour";
/// The projects stand as the person put them, those at rest too.
const PLAIN: &str = r#"{ "display": { "group_idle": false, "own_order": true } }"#;
const RECENT: &str = r#"{ "display": { "recent": true, "group_working": true } }"#;
const BUSY: &str = "1 conversation or mochi at work";

/// Where the first of this name is in the list.
fn place(window: &Harness<App>, name: &str) -> Option<Rect> {
    places(window, &[name.into()]).first().map(|(_, place)| *place)
}

/// How many of this name the list has.
fn count(window: &Harness<App>, name: &str) -> usize {
    places(window, &[name.into()]).len()
}

impl Core {
    /// One more conversation in this project, in which nothing was said.
    fn adds(&self, project: &str, title: &str) -> ThreadId {
        let accounts = self.call::<accounts::List>(json!({}));
        let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap().id;
        let project = self.project(project).id;
        let new = json!({ "projectId": project, "providerId": "echo", "accountId": account, "title": title });
        self.call::<threads::Create>(new).read().unwrap().id
    }

    fn archives(&self, id: ThreadId) {
        self.call::<threads::Archive>(json!({ "threadId": id, "archived": true }));
    }

    fn stops(&self, id: ThreadId) {
        self.does::<turns::Stop>(json!({ "threadId": id }));
    }

    /// Has an agent work for an hour in it.
    fn begins(&self, id: ThreadId) {
        self.call::<turns::Start>(json!({ "threadId": id, "prompt": HOUR }));
    }
}

impl Window<'_> {
    /// Waits until the list has it, or no longer has.
    #[track_caller]
    fn waits_for(&mut self, name: &str, is_there: bool) {
        self.until(name, |window| place(window, name).is_some() == is_there);
        self.wait();
    }

    /// Leaves the pointer on the first of this name.
    #[track_caller]
    fn rests_on(&mut self, name: &str) -> Rect {
        self.until(name, |window| place(window, name).is_some());
        self.wait();
        let at = place(&self.harness, name).unwrap();
        self.harness.event(Event::PointerMoved(at.center()));
        self.wait();
        assert_eq!(place(&self.harness, name), Some(at), "it moves as the pointer comes");
        at
    }

    fn wheels(&mut self, by: f32, phase: TouchPhase, source: MouseWheelSource) {
        let (unit, delta) = (MouseWheelUnit::Point, vec2(0.0, by));
        self.harness.event(Event::MouseWheel { unit, delta, phase, source, modifiers: Modifiers::NONE });
        self.harness.step();
    }

    fn turns_wheel(&mut self, by: f32) {
        self.wheels(by, TouchPhase::Move, MouseWheelSource::Unknown);
        self.harness.run_steps(60);
    }

    /// Lets the time go by in which what leaves the list can be what a person just put away.
    fn lets_time_go(&mut self) {
        self.harness.run_steps(40);
    }

    #[track_caller]
    fn has_still(&self, name: &str, at: Rect) {
        let now = place(&self.harness, name).map(|now| now.top());
        assert!(now.is_some_and(|now| (now - at.top()).abs() < 1.0), "{name} was at {at}, and is at {now:?}");
    }
}

#[test]
fn a_turn_that_ends_or_begins_moves_nothing_under_the_pointer() {
    let Some(core) = keeps("steady-turns", SORTED) else { return };
    let ids = ["Tart", "Cake", "Bread"].map(|name| core.conversation(name, "Hello"));
    ids.into_iter().for_each(|id| core.rests(id));
    let bakes = core.conversation("Bakes", HOUR);
    core.quiet("Garden", 2);
    core.asks("Asks");
    let names = ["site", "Asks", "Bakes", "Bread", "Cake", "Tart"].map(String::from);
    let mut window = core.window();
    window.see("Asks");
    window.see(BUSY);
    window.rests_on("Cake");
    let before = places(&window.harness, &names);
    assert!(!before.iter().any(|(name, _)| name == "Bakes"), "it is folded with those at work: {before:?}");
    core.stops(bakes);
    window.gone(BUSY);
    window.wait();
    assert_eq!(places(&window.harness, &names), before, "the end of a turn moves the list");
    core.begins(ids[1]);
    window.see(BUSY);
    window.wait();
    assert_eq!(places(&window.harness, &names), before, "the start of a turn moves the list");
    // Each goes where it belongs once the pointer is away.
    window.points_away();
    window.waits_for("Bakes", true);
    window.waits_for("Cake", false);
}

#[test]
fn a_mochi_that_begins_to_work_waits_for_the_pointer_to_go_first() {
    let Some(core) = keeps("steady-order", SORTED) else { return };
    let mochis = ["Olive", "Basil", "Mira", "Nox", "Ink", "Ash"];
    let ids = mochis.map(|name| core.mochi(name, None));
    core.mochis_rest();
    core.rests(core.conversation("The shed", "Hello"));
    let names: Vec<_> = mochis.into_iter().chain(["The shed"]).map(String::from).collect();
    let listed =
        |window: &Window| places(&window.harness, &names).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
    let mut window = core.window();
    let at = window.rests_on("The shed");
    let before = listed(&window);
    assert!(!before.contains(&"Ash".into()), "{before:?}");
    let thread = core.call::<Open>(json!({ "agentId": ids[5] })).thread_id;
    core.begins(thread);
    window.see(BUSY);
    window.wait();
    assert_eq!(listed(&window), before);
    window.has_still("The shed", at);
    window.points_away();
    window.waits_for("Ash", true);
    assert_eq!(listed(&window)[0], "Ash");
}

#[test]
fn a_mochi_with_nothing_more_in_hand_stays_under_the_pointer() {
    let Some(core) = keeps("steady-hand", SORTED) else { return };
    let ids = ["Olive", "Basil", "Mira", "Nox", "Ash"].map(|name| core.mochi(name, None));
    core.mochis_rest();
    core.asks("The shed");
    let shed = core.threads().into_iter().find(|thread| thread.title == "The shed").unwrap().id;
    core.puts_on_desk(ids[4], shed, true);
    let mut window = core.window();
    let stack = "Ash: 1 conversation";
    window.waits_for(stack, true);
    let at = window.rests_on("Ash");
    core.puts_on_desk(ids[4], shed, false);
    // What comes after that is there: the list had that news.
    core.adds("site", "The yard");
    window.waits_for("The yard", true);
    window.has_still("Ash", at);
    window.points_away();
    window.waits_for("Ash", false);
}

#[test]
fn what_comes_over_the_pointer_goes_out_of_sight() {
    let Some(core) = keeps("steady-grows", PLAIN) else { return };
    core.mochi("Olive", None);
    core.mochis_rest();
    for name in ["Garden", "Shop", "Kitchen", "Harbour", "Market", "Station"] {
        core.quiet(name, 3);
    }
    let mut window = core.window();
    window.harness.set_size(vec2(1280.0, 600.0));
    // The newest one is the first.
    window.see("Station 2");
    let head = window.rests_on("Olive");
    let at = window.rests_on("Station 1");
    core.mochi("Basil", None);
    window.until("Basil over it", |window| place(window, "Olive") != Some(head));
    window.wait();
    window.has_still("Station 1", at);
    // The list was at its top, and goes back there.
    window.points_away();
    window.see("Basil");
    window.has_still("Olive", head);
    // In a list that was scrolled it holds without the pointer.
    window.rests_on("Station 1");
    window.turns_wheel(-300.0);
    window.points_away();
    let at = place(&window.harness, "Market 1").unwrap();
    // Out of sight it is not drawn: that it works is told beside the list.
    let mira = core.mochi("Mira", None);
    core.mochis_rest();
    core.begins(core.call::<Open>(json!({ "agentId": mira })).thread_id);
    window.see(BUSY);
    window.wait();
    window.has_still("Market 1", at);
    window.rests_on("Market 1");
    window.turns_wheel(900.0);
    window.see("Mira");
}

#[test]
fn a_short_list_holds_what_is_under_the_pointer_too() {
    let Some(core) = keeps("steady-short", PLAIN) else { return };
    core.quiet("Garden", 2);
    core.quiet("Shop", 3);
    let mut window = core.window();
    window.see("Garden 1");
    let top = window.rests_on("Shop");
    let at = window.rests_on("Garden 1");
    let new = core.adds("Shop", "New");
    window.waits_for("New", true);
    window.has_still("Garden 1", at);
    // It gets shorter than it was, and has nothing over it to go up from.
    let last = core.titled("Shop 0").id;
    for (id, name) in [(new, "New"), (last, "Shop 0")] {
        core.archives(id);
        window.waits_for(name, false);
        window.has_still("Garden 1", at);
    }
    window.points_away();
    window.has_still("Shop", top);
    assert!(place(&window.harness, "Garden 1").unwrap().top() < at.top());
}

#[test]
fn a_list_that_takes_another_order_goes_back_to_its_top() {
    let Some(core) = keeps("steady-returns", r#"{ "display": { "group_idle": false } }"#) else { return };
    core.mochi("Olive", None);
    core.mochis_rest();
    let one = core.conversation("One", "Hello");
    core.rests(one);
    core.quiet("Garden", 3);
    let mut window = core.window();
    window.see("One");
    let head = window.rests_on("Olive");
    let at = window.rests_on("Garden 1");
    core.mochi("Basil", None);
    window.until("Basil over it", |window| place(window, "Olive") != Some(head));
    // Its project goes first once the pointer is away.
    core.says(one, "Hello again");
    core.adds("site", "New");
    window.waits_for("New", true);
    window.has_still("Garden 1", at);
    window.points_away();
    let top = |window: &Harness<App>, name: &str| place(window, name).map(|place| place.top());
    window.until("the new order", |window| top(window, "One") < top(window, "Garden 1"));
    window.wait();
    window.has_still("Olive", head);
}

#[test]
fn a_project_that_goes_leaves_the_others_where_they_are() {
    let Some(core) = keeps("steady-leaves", PLAIN) else { return };
    for name in ["Garden", "Shop", "Kitchen"] {
        core.quiet(name, 3);
    }
    let mut window = core.window();
    window.see("Garden 1");
    let at = window.rests_on("Garden 1");
    let shop = place(&window.harness, "Shop 1").unwrap();
    core.call::<projects::Remove>(json!({ "projectId": core.project("Kitchen").id }));
    window.waits_for("Kitchen 1", false);
    window.has_still("Garden 1", at);
    window.has_still("Shop 1", shop);
    window.points_away();
    assert!(place(&window.harness, "Garden 1").unwrap().top() < at.top());
}

#[test]
fn a_line_that_opens_the_others_stays_under_the_pointer() {
    let Some(core) = keeps("steady-more", PLAIN) else { return };
    core.quiet("Garden", 7);
    let mut window = core.window();
    let at = window.rests_on("Show 4 more");
    core.adds("Garden", "New");
    window.waits_for("New", true);
    window.has_still("Show 4 more", at);
    // One of those that are folded asks the person something: it is there at once.
    assert_eq!(place(&window.harness, "Garden 0"), None);
    let asks = core.titled("Garden 0").id;
    core.call::<turns::Start>(json!({ "threadId": asks, "prompt": "/ask Which one?" }));
    window.waits_for("Garden 0", true);
    window.has_still("Show 3 more", at);
    // It stays there once it asks nothing more, and once it is read.
    let at = window.rests_on("Garden 0");
    let folder = window.rests_on("Garden 5");
    window.see("Garden: 1 need you");
    core.stops(asks);
    let asked = |window: &Harness<App>| window.query_all_by_label_contains("Garden: 1 need you").count();
    window.until("nothing asked", |window| asked(window) == 0);
    window.wait();
    window.has_still("Garden 0", at);
    window.hit("Garden 0", |window| place(window, "Garden 0"));
    window.wait();
    window.has_still("Garden 0", at);
    window.has_still("Garden 5", folder);
}

#[test]
fn a_conversation_that_is_put_away_elsewhere_stays_under_the_pointer() {
    let Some(core) = keeps("steady-away", PLAIN) else { return };
    core.quiet("Garden", 4);
    let mut window = core.window();
    let at = window.rests_on("Garden 1");
    core.archives(core.titled("Garden 1").id);
    core.adds("Garden", "New");
    window.waits_for("New", true);
    window.has_still("Garden 1", at);
    window.points_away();
    window.waits_for("Garden 1", false);
    // Another one goes at once: the person does it, with a key. They hold it until the core said so: for the window a
    // frame is a tenth of a second, so on a busy machine its three seconds are over before that.
    window.rests_on("Garden 2");
    window.key(Modifiers::NONE, Key::F13);
    core.archives(core.titled("Garden 2").id);
    let start = Instant::now();
    while place(&window.harness, "Garden 2").is_some() {
        assert!(start.elapsed() < STUCK, "it stays, whatever the person does");
        window.key(Modifiers::NONE, Key::F13);
    }
}

#[test]
fn one_that_begins_to_work_stays_among_the_latest_under_the_pointer() {
    let Some(core) = keeps("steady-recent", RECENT) else { return };
    let ids = ["Tart", "Cake", "Bread"].map(|name| core.conversation(name, "Hello"));
    ids.into_iter().for_each(|id| core.rests(id));
    let mut window = core.window();
    let at = window.rests_on("Cake");
    core.begins(ids[1]);
    window.see(BUSY);
    window.wait();
    window.has_still("Cake", at);
    window.points_away();
    window.waits_for("Cake", false);
}

#[test]
fn what_an_open_mochi_had_in_hand_stays_under_the_pointer() {
    let Some(core) = keeps("steady-desk", SORTED) else { return };
    let mochi = core.mochi("Basil", None);
    core.mochis_rest();
    for name in ["The kitchen", "The shed"] {
        let id = core.conversation(name, "Hello");
        core.rests(id);
        core.puts_on_desk(mochi, id, true);
    }
    let mut window = core.window();
    window.press("Basil: 2 conversations");
    window.until("both under it", |window| ["The kitchen", "The shed"].iter().all(|name| count(window, name) == 2));
    window.lets_time_go();
    // It is there twice, and the first one is that of the mochi.
    let at = window.rests_on("The kitchen");
    let next = place(&window.harness, "The shed").unwrap();
    core.puts_on_desk(mochi, core.titled("The kitchen").id, false);
    // What comes after that is there: the list had that news.
    core.adds("site", "The yard");
    window.waits_for("The yard", true);
    window.has_still("The kitchen", at);
    window.has_still("The shed", next);
    window.points_away();
    window.until("one of it", |window| count(window, "The kitchen") == 1);
}

#[test]
fn the_line_of_what_a_mochi_has_in_hand_stays_under_the_pointer_when_the_last_is_over() {
    let Some(core) = keeps("steady-last", SORTED) else { return };
    let mochi = core.mochi("Basil", None);
    core.mochis_rest();
    let kitchen = core.conversation("The kitchen", "Hello");
    core.rests(kitchen);
    core.puts_on_desk(mochi, kitchen, true);
    let stack = "Basil: 1 conversation";
    let mut window = core.window();
    let at = window.rests_on(stack);
    core.puts_on_desk(mochi, kitchen, false);
    // What comes after that is there: the list had that news.
    core.adds("site", "The yard");
    window.waits_for("The yard", true);
    window.has_still(stack, at);
    // It is there as long as the list is under the pointer, wherever that goes.
    window.rests_on("The yard");
    core.adds("site", "The barn");
    window.waits_for("The barn", true);
    window.has_still(stack, at);
    window.points_away();
    window.waits_for(stack, false);
}

#[test]
fn a_subagent_that_ends_stays_under_the_pointer() {
    let Some(core) = keeps("steady-crew", PLAIN) else { return };
    core.conversation(
        "Count the bikes",
        "/run boite delegate spawn [sleep:60000] Counted. --title Station\nI wait for it",
    );
    let mut window = core.window();
    window.click("1 subagent at work");
    window.waits_for("Station", true);
    window.lets_time_go();
    let at = window.rests_on("Station");
    core.stops(core.titled("Station").id);
    window.gone("1 subagent at work");
    window.wait();
    window.has_still("Station", at);
    window.points_away();
    window.waits_for("Station", false);
}

#[test]
fn a_subagent_is_under_each_mochi_that_has_its_conversation() {
    let Some(core) = keeps("steady-crews", PLAIN) else { return };
    let names = ["Olive", "Basil"];
    let mochis = names.map(|name| core.mochi(name, None));
    core.mochis_rest();
    let bikes = core.conversation(
        "Count the bikes",
        "/run boite delegate spawn [sleep:60000] Counted. --title Station\nI wait for it",
    );
    mochis.into_iter().for_each(|mochi| core.puts_on_desk(mochi, bikes, true));
    let mut window = core.window();
    window.click("1 subagent at work");
    window.waits_for("Station", true);
    names.iter().for_each(|name| window.press(&format!("{name}: 1 conversation")));
    window.until("one in each place", |window| count(window, "Station") == 3);
}

#[test]
fn the_mochis_of_every_machine_come_as_the_filter_goes() {
    let Some(core) = keeps("steady-filter", PLAIN) else { return };
    let Some(other) = Core::paced("steady-filter-other", 0) else { return };
    core.joins(&other);
    core.calls(&other, "Attic");
    for (core, name) in [(&core, "Olive"), (&other, "Basil")] {
        core.mochi(name, None);
        core.mochis_rest();
    }
    let mut window = core.window();
    window.waits_for("Olive", true);
    window.waits_for("Basil", true);
    window.click("Display options");
    window.tick("Attic");
    window.key(Modifiers::NONE, Key::Escape);
    window.waits_for("Olive", false);
    window.rests_on("Basil");
    window.click("Remove the Attic filter");
    window.waits_for("Olive", true);
}

#[test]
fn a_list_that_is_pulled_past_its_end_springs_back() {
    let Some(core) = keeps("steady-springs", PLAIN) else { return };
    for name in ["Garden", "Shop", "Kitchen", "Harbour", "Market", "Station"] {
        core.quiet(name, 3);
    }
    let mut window = core.window();
    window.harness.set_size(vec2(1280.0, 600.0));
    window.rests_on("Station 1");
    window.turns_wheel(-5000.0);
    let at = place(&window.harness, "Garden 1").unwrap();
    let fingers = MouseWheelSource::Trackpad;
    window.wheels(0.0, TouchPhase::Start, fingers);
    (0..6).for_each(|_| window.wheels(-40.0, TouchPhase::Move, fingers));
    let pulled = place(&window.harness, "Garden 1").unwrap();
    assert!(pulled.top() < at.top() - 2.0, "it goes no further than its end: {at} then {pulled}");
    window.wheels(0.0, TouchPhase::End, fingers);
    window.harness.run_steps(60);
    window.has_still("Garden 1", at);
}

#[test]
fn a_project_at_rest_that_grows_moves_none_of_the_others() {
    let Some(core) = keeps("steady-foot", SORTED) else { return };
    core.asks("Asks");
    core.quiet("Garden", 2);
    core.quiet("Shop", 3);
    let mut window = core.window();
    window.see("Garden 1");
    let on = |window: &Window| {
        let tops = ["Shop", "Garden"].map(|name| place(&window.harness, name).unwrap().top());
        if tops[0] < tops[1] { ("Shop 1", "Garden") } else { ("Garden 1", "Shop") }
    };
    window.points_away();
    let (first, last) = on(&window);
    let at = window.rests_on(first);
    core.adds(last, "New");
    window.waits_for("New", true);
    window.has_still(first, at);
}
