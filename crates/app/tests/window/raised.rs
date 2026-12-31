//! A prompt goes to the top of the page as it leaves the box, and its answer has the room under it.

use super::{Core, Window};
use api::{projects, threads, turns};
use app::App;
use egui::{Event, Modifiers, MouseWheelSource, MouseWheelUnit, Rect, TouchPhase, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;
use std::sync::atomic::Ordering::Relaxed;

const BIKES: &str = "of the shelf";

/// Where all that says this is, but for the marks that lead to it, from the top.
fn places(window: &Harness<App>, text: &str) -> Vec<Rect> {
    let all = window.query_all_by_label_contains(text);
    let said = all.filter(|it| !it.accesskit_node().label().is_some_and(|label| label.starts_with("Go to message")));
    let mut places: Vec<_> = said.map(|it| it.rect()).collect();
    places.sort_by(|a, b| a.top().total_cmp(&b.top()));
    places
}

fn place(window: &Harness<App>, text: &str) -> Option<Rect> {
    places(window, text).first().copied()
}

impl Core {
    /// A conversation with more to read than a window shows.
    fn long(&self, title: &str) {
        let all = (0..300).fold("/say ".to_string(), |all, nth| format!("{all}Bike {nth} {BIKES}.  "));
        self.rests(self.conversation(title, &all));
    }
}

impl Window<'_> {
    /// Where the first prompt of a conversation stands: at the top of the page.
    fn head(&mut self) -> f32 {
        self.click("Fresh");
        self.see("Good morning");
        self.wait();
        place(&self.harness, "Good morning").unwrap().top()
    }

    #[track_caller]
    fn is_raised(&self, prompt: &str, head: f32) {
        let [prompt, bikes] = [prompt, BIKES].map(|text| place(&self.harness, text));
        assert!(prompt.is_some_and(|at| (at.top() - head).abs() < 1.5), "it is at {prompt:?} and not at {head}");
        assert!(bikes.is_none_or(|at| at.bottom() < head), "what was said before is still there, at {bikes:?}");
    }

    /// Waits for what was said before to come back in view.
    #[track_caller]
    fn lowers(&mut self, head: f32) {
        self.until("what was said before", |window| place(window, BIKES).is_some_and(|at| at.bottom() > head + 60.0));
    }
}

#[test]
fn a_prompt_that_leaves_the_box_goes_to_the_top_until_its_agent_works() {
    let Some(core) = Core::paced("raised", 0) else { return };
    core.rests(core.conversation("Fresh", "Good morning\n/say Hello"));
    core.long("Shelf");
    // What the next turn runs on is said over its prompt.
    let shelf = core.threads().iter().find(|thread| thread.title == "Shelf").unwrap().id;
    core.call::<threads::Update>(json!({ "threadId": shelf, "effort": "low" }));
    let mut window = core.window();
    // What was said before has room over two prompts of several lines.
    window.harness.set_size(vec2(1280.0, 1000.0));
    let head = window.head();
    window.click("Shelf");
    window.see(BIKES);
    window.write("And the chains?\n/pause 60000\n/say They are oiled");
    window.harness.run_steps(2);
    window.is_raised("And the chains?", head);
    // The core has it, and nothing is said yet.
    window.see("Stop");
    window.wait();
    window.is_raised("And the chains?", head);
    window.click("Stop");
    window.lowers(head);

    window.write("And the wheels?\n/pause 1500\n/call\n/pause 60000\n/say They are round");
    window.harness.run_steps(2);
    window.is_raised("And the wheels?", head);
    window.lowers(head);
}

#[test]
fn who_scrolled_away_from_their_prompt_stays_there_until_they_ask_for_the_end() {
    let Some(core) = Core::paced("raised-left", 0) else { return };
    core.rests(core.conversation("Fresh", "Good morning\n/say Hello"));
    core.long("Shelf");
    let mut window = core.window();
    // What was said before has room over two prompts of several lines.
    window.harness.set_size(vec2(1280.0, 1000.0));
    let head = window.head();
    window.click("Shelf");
    window.see(BIKES);
    window.write("And the wheels?\n/pause 1500\n/call\n/pause 60000\n/say They are round");
    window.harness.run_steps(2);
    window.is_raised("And the wheels?", head);
    let middle = window.harness.ctx.content_rect().center();
    let scrolls = |window: &mut Window, by: f32| {
        window.harness.event(Event::PointerMoved(middle));
        let (unit, phase, source) = (MouseWheelUnit::Point, TouchPhase::Move, MouseWheelSource::Unknown);
        let modifiers = Modifiers::NONE;
        window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, by), phase, source, modifiers });
        window.harness.run_steps(30);
    };
    scrolls(&mut window, 100.0);
    let at = |window: &Window| place(&window.harness, "And the wheels?").map(|at| at.top());
    let was = at(&window).unwrap();
    assert!(was > head + 60.0, "it did not scroll: the prompt is at {was}");
    window.until("its work", |window| window.query_all_by_label_contains("fake_tool").next().is_some());
    window.wait();
    assert_eq!(at(&window), Some(was), "the work of the agent moves the page");
    window.follow("Jump to newest");
    window.lowers(head);

    window.click("Stop");
    window.gone("Stop");
    // The button gives the page back before the agent does anything, too.
    window.write("And the bells?\n/pause 60000\n/say They ring");
    window.harness.run_steps(2);
    window.is_raised("And the bells?", head);
    scrolls(&mut window, 100.0);
    window.follow("Jump to newest");
    window.lowers(head);
}

/// Over an empty page nobody could tell what became of it.
#[test]
fn a_prompt_that_waits_over_the_box_leaves_the_page_as_it_was() {
    let Some(core) = Core::paced("raised-waits", 0) else { return };
    core.rests(core.conversation("Fresh", "Good morning\n/say Hello"));
    core.long("Shelf");
    let door = core.guarded();
    let mut window = core.window();
    let head = window.head();
    window.click("Shelf");
    window.see(BIKES);
    // The core goes away with the prompt.
    door.is_deaf.store(true, Relaxed);
    window.write("And the chains?\n/say They are oiled");
    window.harness.run_steps(2);
    window.is_raised("And the chains?", head);
    door.cuts();
    window.lowers(head);
    door.is_deaf.store(false, Relaxed);
    door.cuts();
    window.until("the answer", |window| places(window, "They are oiled").len() > 1);
    window.gone("Stop");
    window.lowers(head);

    // Nothing begins in a project that was put away.
    let project = core.threads()[0].project_id;
    core.call::<projects::Archive>(json!({ "projectId": project, "archived": true }));
    window.write("And the wheels?\n/say They are round");
    window.see("Edit this waiting message: And the wheels?");
    window.wait();
    let said = place(&window.harness, "They are oiled").expect("what was said before is still there");
    assert!(said.bottom() > head + 60.0, "it is out of view, at {said:?}");
}

#[test]
fn a_prompt_that_begins_by_itself_stays_where_it_is_as_its_answer_begins() {
    let Some(core) = Core::paced("raised-alone", 0) else { return };
    core.long("Shelf");
    let thread = core.threads()[0].id;
    let mut window = core.window();
    window.click("Shelf");
    window.see("1 new message");
    window.hit("1 new message", |window| window.query_by_label("1 new message").map(|link| link.rect()));
    window.gone("1 new message");
    let prompt = "Two bikes\n/pause 3000\n/shell echo Here they are\n/pause 60000\n/say That is all";
    core.call::<turns::Start>(json!({ "threadId": thread, "prompt": prompt }));
    window.see("Two bikes");
    window.wait();
    let before = place(&window.harness, "Two bikes").unwrap().top();
    let said = places(&window.harness, "Here they are").len();
    window.until("the answer", |window| places(window, "Here they are").len() > said);
    window.wait();
    let after = place(&window.harness, "Two bikes").unwrap().top();
    assert!((after - before).abs() < 2.0, "it was at {before}, and is at {after}");
}
