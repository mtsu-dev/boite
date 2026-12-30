//! A click on a conversation opens it, and moves nothing in the list: not under the pointer, and not once it leaves.

use super::{Core, STUCK, Window, cards::keeps};
use api::{
    ThreadId,
    mochis::{Open, PutOnDesk},
    threads::ThreadStatus,
    turns,
};
use app::App;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, accesskit::Role, pos2, vec2};
use egui_kittest::{
    Harness,
    kittest::{By, NodeT, Queryable},
};
use serde_json::json;
use std::{
    thread,
    time::{Duration, Instant},
};

/// Those at work and those at rest have a part of their own, and the projects stand as the person put them.
pub(super) const SORTED: &str = r#"{ "display": { "group_working": true, "group_idle": true, "own_order": true } }"#;
/// As wide as the list is.
const WIDE: f32 = 312.0;
/// The line that folds what Basil has in hand.
const STACK: &str = "Basil: 1 conversation";

/// `count` names that begin with this.
fn named(name: &str, count: usize) -> impl Iterator<Item = String> {
    [name.to_string()].into_iter().chain((0..count).map(move |nth| format!("{name} {nth}")))
}

/// Where these are in the list, from the top. A mochi says how it is after its name.
pub(super) fn places(window: &Harness<App>, names: &[String]) -> Vec<(String, Rect)> {
    let buttons = window.query_all_by_role(Role::Button);
    let mut all: Vec<_> = buttons
        .filter_map(|button| {
            let label = button.accesskit_node().label()?;
            let name = names.iter().find(|name| label.split(',').next() == Some(name))?;
            Some((name.clone(), button.rect())).filter(|(_, place)| place.right() <= WIDE)
        })
        .collect();
    all.sort_by(|(_, one), (_, other)| one.top().total_cmp(&other.top()));
    all
}

fn button(pos: Pos2, button: PointerButton) -> [Event; 2] {
    [true, false].map(|pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE })
}

impl Window<'_> {
    pub(super) fn points_away(&mut self) {
        self.harness.event(Event::PointerMoved(pos2(800.0, 300.0)));
        self.wait();
    }

    /// Nobody uses it for ten minutes.
    fn is_left(&mut self) {
        let now = self.harness.ctx.input(|input| input.time);
        self.harness.input_mut().time = Some(now + 600.0);
        self.harness.step();
        self.harness.input_mut().time = None;
        self.wait();
    }

    /// Opens the last of this name in the list, with a click or from its menu, then goes to it: nothing moves.
    #[track_caller]
    fn opens_in_place(&mut self, names: &[String], name: &str, by_menu: bool) {
        self.until(name, |window| places(window, names).iter().any(|(own, _)| own == name));
        // What came while the pointer was there is not put in its place yet.
        self.points_away();
        let before = places(&self.harness, names);
        let pos = before.iter().rfind(|(own, _)| own == name).unwrap().1.center();
        self.harness.event(Event::PointerMoved(pos));
        self.harness.run_steps(2);
        for event in button(pos, if by_menu { PointerButton::Secondary } else { PointerButton::Primary }) {
            self.harness.event(event);
            self.harness.run_steps(2);
        }
        if by_menu {
            self.click("Open");
        }
        self.wait();
        let says = By::new().role(Role::Button).label_contains(name);
        let is_open = self.harness.query_all(says).any(|title| title.rect().left() >= WIDE);
        assert!(is_open, "{name} is not on screen, in {:#?}", self.harness.root());
        assert_eq!(places(&self.harness, names), before, "a click on {name} moves the list under the pointer");
        self.points_away();
        assert_eq!(places(&self.harness, names), before, "a click on {name} moves the list once the pointer is away");
    }

    #[track_caller]
    fn opens_still(&mut self, names: &[String], name: &str) {
        self.opens_in_place(names, name, false);
    }

    /// Goes back to the last one by what is over the list, and the pointer stays where it is.
    fn goes_back(&mut self) {
        self.harness.get_by_role_and_label(Role::Button, "Back").click_accesskit();
        self.wait();
    }
}

impl Core {
    /// One that waits for an answer of the person: until then it is at work, and listed elsewhere.
    #[track_caller]
    pub(super) fn asks(&self, name: &str) {
        let id = self.conversation(name, "/ask Which one?");
        let start = Instant::now();
        while self.threads().iter().any(|thread| thread.id == id && thread.status != ThreadStatus::Waiting) {
            assert!(start.elapsed() < STUCK, "{name} never asks");
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub(super) fn puts_on_desk(&self, mochi: api::MochiId, thread: ThreadId, watched: bool) {
        self.call::<PutOnDesk>(json!({ "agentId": mochi, "watchThreadId": thread, "watched": watched }));
    }
}

#[test]
fn a_click_on_a_conversation_moves_nothing_in_the_list() {
    let Some(core) = keeps("clicks-all", SORTED) else { return };
    // Read or not, at work, on the person, and more of them than a project shows at rest.
    for nth in 0..6 {
        core.rests(core.conversation(&format!("News {nth}"), "Hello"));
    }
    core.conversation("Bakes", "/slow 60000\nThis takes an hour");
    core.asks("Asks");
    core.rests(core.conversation("Breaks", "/fail The oven is cold"));
    for name in ["Garden", "Shop", "Kitchen"] {
        core.quiet(name, 5);
    }
    let rest = ["Garden", "Shop", "Kitchen"].into_iter().flat_map(|name| named(name, 5));
    let names = ["site", "Bakes", "Asks", "Breaks"].map(String::from).into_iter().chain(named("News", 6)).chain(rest);
    let names: Vec<_> = names.collect();
    let mut window = core.window();
    window.harness.set_size(vec2(1280.0, 1400.0));
    window.see("Kitchen 4");
    for name in ["News 0", "Breaks", "Garden 3", "News 3", "Shop 4", "Asks", "Garden 4", "News 0"] {
        window.opens_still(&names, name);
    }
}

#[test]
fn what_a_person_leaves_at_work_stays_where_it_was() {
    let Some(core) = keeps("clicks-works", SORTED) else { return };
    let ids = ["Bread", "Cake", "Tart"].map(|name| core.conversation(name, "Hello"));
    ids.into_iter().for_each(|id| core.rests(id));
    let names = ["site", "Bread", "Cake", "Tart"].map(String::from);
    let mut window = core.window();
    window.opens_still(&names, "Bread");
    core.call::<turns::Start>(json!({ "threadId": ids[0], "prompt": "/slow 60000\nThis takes an hour" }));
    window.see("Stop");
    window.opens_still(&names, "Cake");
    window.opens_still(&names, "Bread");
    // The one on screen is in the list however the part of those at work is.
    for _ in 0..2 {
        window.click("site: 1 working");
        window.wait();
    }
    window.opens_still(&names, "Tart");
    // The list is put in order once nobody uses the window.
    window.is_left();
    let left: Vec<_> = places(&window.harness, &names).into_iter().map(|(name, _)| name).collect();
    assert!(left.len() == 3 && !left.contains(&names[1]), "{left:?} are listed");
}

#[test]
fn a_failure_that_is_read_moves_nothing() {
    let Some(core) = keeps("clicks-fails", SORTED) else { return };
    core.conversation("Bakes", "/slow 60000\nThis takes an hour");
    core.rests(core.conversation("Breaks", "/fail The oven is cold"));
    core.quiet("Garden", 2);
    let names = ["site", "Breaks", "site: 1 working"].map(String::from).into_iter().chain(named("Garden", 2));
    let names: Vec<_> = names.collect();
    let mut window = core.window();
    // The head of the project has room for the failure alone, and those at work are a line under it.
    window.see("site: 1 working");
    window.opens_still(&names, "Breaks");
}

#[test]
fn a_project_that_shows_all_keeps_the_line_that_folds_it() {
    let Some(core) = keeps("clicks-more", SORTED) else { return };
    core.quiet("Shop", 2);
    core.quiet("Garden", 6);
    let names: Vec<_> = named("Garden", 6).chain(named("Shop", 2)).chain(["Show less".into()]).collect();
    let mut window = core.window();
    window.click("Show 3 more");
    window.see("Show less");
    window.wait();
    let rows = places(&window.harness, &names).into_iter().filter(|(name, _)| name.starts_with("Garden "));
    let rows: Vec<_> = rows.map(|(name, _)| name).collect();
    assert_eq!(rows.len(), 6);
    window.opens_still(&names, &rows[5]);
    window.opens_still(&names, &rows[0]);
    window.click("Show less");
    window.see("Show 3 more");
}

#[test]
fn a_project_that_was_opened_far_down_is_short_once_it_was_folded() {
    let Some(core) = keeps("clicks-deep", SORTED) else { return };
    core.quiet("Garden", 6);
    let names: Vec<_> = named("Garden", 6).collect();
    let mut window = core.window();
    window.click("Show 3 more");
    window.see("Show less");
    window.wait();
    let rows: Vec<_> = places(&window.harness, &names).into_iter().map(|(name, _)| name).skip(1).collect();
    window.opens_still(&names, &rows[5]);
    // The one on screen is not folded, and those above it neither.
    window.click("Show less");
    window.gone("Show less");
    window.opens_still(&names, &rows[0]);
    assert_eq!(places(&window.harness, &names).len(), 7);
    let head = |window: &Harness<App>| places(window, &names).into_iter().find(|(name, _)| name == "Garden");
    window.hit("Garden", |window| Some(head(window)?.1));
    window.until("the project alone", |window| places(window, &names).len() == 1);
    window.hit("Garden", |window| Some(head(window)?.1));
    window.see("Show 3 more");
}

/// Its agent ends when this says so.
#[cfg(unix)]
#[test]
fn an_answer_that_is_read_far_down_leaves_the_line_that_folds_its_project() {
    let Some(core) = keeps("clicks-less", SORTED) else { return };
    let old = core.conversation("Old", "/shell until [ -e go ]; do sleep 0.1; done; echo Done");
    let known = core.threads().into_iter().find(|thread| thread.id == old).unwrap();
    for nth in 0..6 {
        core.call::<api::threads::Create>(json!({
            "projectId": known.project_id, "providerId": "echo", "accountId": known.account_id,
            "title": format!("Page {nth}"),
        }));
    }
    core.quiet("Shop", 1);
    let names = ["Old", "Show less", "Shop 0"].map(String::from).into_iter().chain(named("Page", 6));
    let names: Vec<_> = names.collect();
    let mut window = core.window();
    // At work it is folded. Then it ends under all the others, with something to read.
    window.click("Show 3 more");
    window.see("Show less");
    std::fs::write(core.folder.join("site/go"), "").unwrap();
    core.rests(old);
    window.points_away();
    window.until("its row", |window| places(window, &names).iter().any(|(name, _)| name == "Old"));
    window.opens_still(&names, "Old");
    window.see("Show less");
}

#[test]
fn a_click_at_the_edge_of_the_list_scrolls_nothing() {
    for (name, by_menu) in [("clicks-edge", false), ("clicks-edge-menu", true)] {
        let Some(core) = keeps(name, r#"{ "display": { "own_order": true, "group_idle": false } }"#) else { return };
        let projects = ["Alder", "Birch", "Cedar", "Elm", "Fig", "Hazel", "Juniper", "Maple", "Oak"];
        projects.iter().for_each(|name| core.quiet(name, 3));
        let names: Vec<_> = projects.into_iter().flat_map(|name| named(name, 3)).collect();
        let mut window = core.window();
        // The newest one is the first.
        window.see("Oak 0");
        window.wait();
        let foot = window.harness.get_by_role_and_label(Role::Button, "Settings").rect().top();
        let is_in_view = |(name, place): &(String, Rect)| name.contains(' ') && place.center().y < foot - 20.0;
        let last = places(&window.harness, &names).into_iter().rfind(is_in_view).unwrap().0;
        window.opens_in_place(&names, &last, by_menu);
    }
}

#[test]
fn one_that_comes_from_elsewhere_is_listed_once_the_pointer_leaves() {
    let Some(core) = keeps("clicks-elsewhere", SORTED) else { return };
    core.asks("Asks");
    core.quiet("Garden", 1);
    let names: Vec<_> = ["site", "Asks"].map(String::from).into_iter().chain(named("Garden", 1)).collect();
    let mut window = core.window();
    window.opens_still(&names, "Garden 0");
    window.opens_still(&names, "Asks");
    window.click("Inactive · 1");
    window.wait();
    let before = places(&window.harness, &names);
    assert_eq!(before.len(), 2, "the projects at rest are folded");
    window.goes_back();
    assert_eq!(places(&window.harness, &names), before, "the list moves under the pointer");
    window.points_away();
    window.until("its row", |window| places(window, &names).len() == 4);
}

#[test]
fn projects_at_rest_make_room_for_what_another_machine_has() {
    let Some(core) = keeps("clicks-machines", SORTED) else { return };
    let Some(other) = Core::paced("clicks-machines-other", 0) else { return };
    core.joins(&other);
    core.quiet("Garden", 1);
    core.quiet("Shop", 1);
    // The project of the next conversation is there, and stays a card.
    core.quiet("Attic", 1);
    other.asks("Asks");
    // The other one is heard last, and until then nothing but those at rest is there to show.
    let mut window = core.window();
    window.see("Asks");
    window.points_away();
    window.see("Inactive · 2");
}

#[test]
fn projects_that_all_rest_stay_where_they_are() {
    let Some(core) = keeps("clicks-rest", SORTED) else { return };
    let projects = ["Garden", "Shop", "Kitchen"];
    projects.iter().for_each(|name| core.quiet(name, 2));
    let names: Vec<_> = projects.into_iter().flat_map(|name| named(name, 2)).collect();
    let mut window = core.window();
    window.see("Garden 0");
    for name in ["Shop 1", "Kitchen 0", "Garden 0"] {
        window.opens_still(&names, name);
    }
}

#[test]
fn a_mochi_opens_and_nothing_moves_until_a_person_unfolds_what_it_has() {
    let Some(core) = keeps("clicks-mochi", SORTED) else { return };
    let mochis = ["Olive", "Basil", "Mira", "Nox", "Ink", "Ash"];
    let ids = mochis.map(|name| core.mochi(name, None));
    core.mochis_rest();
    let painted = core.conversation("The kitchen", "/say Painted.");
    core.rests(painted);
    core.rests(core.conversation("The shed", "/say Swept."));
    core.puts_on_desk(ids[1], painted, true);
    let titles = ["site", "The kitchen", "The shed"];
    let names: Vec<_> = mochis.into_iter().chain(titles).map(String::from).collect();
    let mut window = core.window();
    // What a mochi has in hand stands in its project too, and stays folded under the mochi whichever of them is opened.
    for name in ["The kitchen", "The shed", "Basil", "Olive"] {
        window.opens_still(&names, name);
    }
    let count =
        |window: &Window| places(&window.harness, &names).iter().filter(|(name, _)| name == "The kitchen").count();
    assert_eq!(count(&window), 1);
    let place = |window: &Window| places(&window.harness, &[STACK.into()]).pop().expect("what Basil has in hand").1;
    let before = place(&window);
    window.press(STACK);
    window.wait();
    assert_eq!((count(&window), place(&window)), (2, before), "it is not unfolded under the hand");
    window.opens_still(&names, "The shed");
    window.press(STACK);
    window.wait();
    assert_eq!((count(&window), place(&window)), (1, before));
}

#[test]
fn what_a_mochi_has_in_hand_is_told_in_one_line() {
    let Some(core) = keeps("clicks-stack", SORTED) else { return };
    let basil = core.mochi("Basil", None);
    core.mochis_rest();
    let rests = core.conversation("Rests", "/say Painted.");
    core.rests(rests);
    let bakes = core.conversation("Bakes", "/slow 60000\nThis takes an hour");
    core.asks("Asks");
    for id in [rests, bakes, core.titled("Asks").id] {
        core.puts_on_desk(basil, id, true);
    }
    let stack = "Basil: 3 conversations, Needs you 1, Working 1";
    let mut window = core.window();
    window.press(stack);
    // What needs the person comes first, then what is at work, whichever was given first.
    let names = ["Rests", "Bakes", "Asks", "site"].map(String::from);
    let under = |window: &Harness<App>| {
        places(window, &names).into_iter().map(|(name, _)| name).take_while(|name| name != "site").collect::<Vec<_>>()
    };
    window.until("all under it", |window| under(window) == ["Asks", "Bakes", "Rests"]);
    drop(window);
    // It is as the person left it in the next window.
    let mut window = core.window();
    window.until("all under it still", |window| under(window).len() == 3);
    window.press(stack);
    window.until("none under it", |window| under(window).is_empty());
}

#[test]
fn mochis_that_are_read_leave_the_list_where_it_is() {
    let Some(core) = keeps("clicks-replies", SORTED) else { return };
    let mochis = ["Olive", "Basil", "Mira", "Nox", "Ink", "Ash"];
    for name in mochis {
        let mochi = core.mochi(name, None);
        core.rests(core.call::<Open>(json!({ "agentId": mochi })).thread_id);
    }
    core.mochis_rest();
    core.rests(core.conversation("The shed", "Hello"));
    let names: Vec<_> = mochis.into_iter().chain(["Show less", "site", "The shed"]).map(String::from).collect();
    let mut window = core.window();
    window.see("6 mochis have replies to read");
    window.click("2 more at rest");
    window.see("Show less");
    // The last two are read there, and no reply is left.
    for name in mochis {
        window.opens_still(&names, name);
    }
    window.click("Show less");
    window.see("1 more at rest");
}

#[test]
fn a_failure_that_is_read_keeps_its_place_under_a_mochi() {
    let Some(core) = keeps("clicks-read", SORTED) else { return };
    let basil = core.mochi("Basil", None);
    core.mochis_rest();
    let bakes = core.conversation("Bakes", "/slow 60000\nThis takes an hour");
    let breaks = core.conversation("Breaks", "/fail The oven is cold");
    core.rests(breaks);
    for id in [bakes, breaks] {
        core.puts_on_desk(basil, id, true);
    }
    let names = ["Bakes", "Breaks", "site"].map(String::from);
    let under = |window: &Harness<App>| {
        places(window, &names).into_iter().map(|(name, _)| name).take_while(|name| name != "site").collect::<Vec<_>>()
    };
    let mut window = core.window();
    window.press("Basil: 2 conversations, Failed 1, Working 1");
    window.until("both under it", |window| under(window) == ["Breaks", "Bakes"]);
    window.opens_still(&names, "Breaks");
    window.see("Basil: 2 conversations, Working 1");
    // It is put in its place once nobody uses the window.
    window.is_left();
    assert_eq!(under(&window.harness), ["Bakes", "Breaks"]);
}

#[test]
fn what_is_opened_under_a_mochi_is_not_added_to_its_project() {
    let Some(core) = keeps("clicks-under", SORTED) else { return };
    let ids = ["Basil", "Olive"].map(|name| core.mochi(name, None));
    core.mochis_rest();
    core.asks("Asks");
    let bakes = core.conversation("Bakes", "/slow 60000\nThis takes an hour");
    core.quiet("Garden", 1);
    // The project of the next conversation is there, and stays a card.
    core.quiet("Attic", 1);
    let grows = core.threads().into_iter().find(|thread| thread.title == "Garden 0").unwrap().id;
    core.puts_on_desk(ids[0], bakes, true);
    core.puts_on_desk(ids[1], grows, true);
    let names = ["Basil", "Olive", "site", "Asks", "Bakes", "Garden", "Garden 0", "Inactive · 1"].map(String::from);
    let count = |window: &Window, name: &str| {
        places(&window.harness, &names).into_iter().filter(|(own, _)| own == name).count()
    };
    let mut window = core.window();
    window.click("Inactive · 1");
    window.gone("Garden 0");
    for (stack, name) in [("Basil: 1 conversation, Working 1", "Bakes"), ("Olive: 1 conversation", "Garden 0")] {
        window.press(stack);
        window.until(name, |window| places(window, &names).iter().any(|(own, _)| own == name));
        window.wait();
        assert_eq!(count(&window, name), 1, "{name} is folded in its project");
        window.opens_still(&names, name);
        assert_eq!(count(&window, name), 1);
    }
}

#[test]
fn a_mochi_whose_replies_are_read_keeps_its_height() {
    let Some(core) = keeps("clicks-tall", SORTED) else { return };
    let mochis = ["Olive", "Basil", "Mira", "Nox", "Ink", "Ash"];
    // Each says a little more than the one before it: beside its count one of them needs a line that it would not need
    // without.
    for (nth, name) in mochis.into_iter().enumerate() {
        let thread = core.call::<Open>(json!({ "agentId": core.mochi(name, None) })).thread_id;
        core.rests(thread);
        core.call::<turns::Start>(
            json!({ "threadId": thread, "prompt": format!("/fail {}", "n".repeat(26 + 4 * nth)) }),
        );
        core.rests(thread);
    }
    core.mochis_rest();
    let names = mochis.map(String::from);
    let mut window = core.window();
    window.see("New mochi");
    for name in mochis {
        window.opens_still(&names, name);
    }
}

#[test]
fn what_a_mochi_has_in_hand_is_not_unfolded_where_its_project_is_folded() {
    let Some(core) = keeps("clicks-hand", SORTED) else { return };
    let basil = core.mochi("Basil", None);
    core.mochis_rest();
    let painted = core.conversation("The kitchen", "/say Painted.");
    core.rests(painted);
    core.rests(core.conversation("The shed", "/say Swept."));
    core.puts_on_desk(basil, painted, true);
    let names = ["Basil", "site", "The kitchen", "The shed"].map(String::from);
    let mut window = core.window();
    window.opens_still(&names, "The kitchen");
    window.opens_still(&names, "The shed");
    // Its name is over the conversation too.
    let site = |window: &Harness<App>| places(window, &names).into_iter().find(|(name, _)| name == "site");
    window.hit("site", |window| Some(site(window)?.1));
    window.points_away();
    let listed =
        |window: &Window| places(&window.harness, &names).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
    assert_eq!(listed(&window), ["Basil", "site"], "the project is folded");
    window.goes_back();
    assert_eq!(listed(&window), ["Basil", "site"]);
    window.press(STACK);
    window.wait();
    assert_eq!(listed(&window), ["Basil", "The kitchen", "site"]);
    // The person unfolded it: it is so when the list is put in order.
    window.is_left();
    assert_eq!(listed(&window), ["Basil", "The kitchen", "site"]);
}
