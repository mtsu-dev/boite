//! What a person sees of the work of agents, and does about it.

use super::{Core, STUCK, Window};
use api::{threads, turns::Steer};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, TouchPhase, accesskit::Role, vec2};
use egui_kittest::{
    Harness, Node,
    kittest::{By, NodeT, Queryable},
};
use serde_json::json;
use std::time::{Duration, Instant};

/// The marks at the side of a conversation, which are one button.
fn column<'a>(window: &'a Window) -> Node<'a> {
    let goes = By::new().role(Role::Button).label_contains("Go to message");
    window.harness.query_all(goes).last().expect("the marks")
}

#[test]
fn a_person_opens_what_an_agent_did() {
    let Some(core) = Core::start("runs") else { return };
    core.conversation("Two commands", "/tool one\n/tool two\nBoth are done");
    let mut window = core.window();
    window.click("Two commands");
    window.see("Worked for");
    assert!(window.harness.query_by_label_contains("echo one").is_none(), "nothing is open at first");
    window.steps();
    window.press("Ran 2 commands");
    assert!(window.harness.query_by_label_contains("$ echo one").is_none(), "a step is only its line");
    window.click("echo one");
    window.see("$ echo one");
    window.press("Ran 2 commands");
    window.until("the end of the steps", |window| window.query_all_by_label_contains("echo one").next().is_none());
    // One alone is counted too: what it ran is in its card.
    core.conversation("One command", "/tool three\nIt is done");
    window.click("One command");
    window.see("It is done");
    window.see("Worked for");
    assert!(window.harness.query_by_label_contains("echo three").is_none(), "nothing is open at first");
    window.steps();
    window.press("Ran 1 command");
    window.see("$ echo three");
}

#[test]
fn a_person_looks_into_the_wave_of_a_turn() {
    let Some(core) = Core::paced("wave", 1) else { return };
    core.conversation("Two commands", "/tool one\n/tool two\nBoth are done");
    let mut window = core.window();
    window.click("Two commands");
    window.see("Worked for");
    window.switch("Wave");
    // The arrows go over the steps of the wave, from its end, and Enter opens the one they are on.
    let wave = |window: &Harness<App>| window.get_by_role_and_label(Role::Slider, "The work of this turn").value();
    let there = |window: &Harness<App>| window.query_by_role_and_label(Role::Slider, "The work of this turn").is_some();
    window.until("the wave", there);
    window.harness.get_by_role_and_label(Role::Slider, "The work of this turn").focus();
    window.harness.step();
    for _ in 0..4 {
        if wave(&window.harness).as_deref() == Some("echo two") {
            break;
        }
        window.key(Modifiers::NONE, Key::ArrowLeft);
    }
    assert_eq!(wave(&window.harness).as_deref(), Some("echo two"));
    window.key(Modifiers::NONE, Key::Enter);
    window.see("$ echo two");
    window.press("Fold");
    window.until("the end of the steps", |window| window.query_by_label_contains("$ echo two").is_none());
    // Once something else was asked it is a sign, that opens as its wave and then as its steps. A thought that
    // lasts gives the second turn a sign too: this one is known by what it did.
    window.ask("What else?");
    for opens in ["Show the wave of this turn", "Show the steps"] {
        window.until(opens, |window| {
            let mut signs = window.query_all_by_label_contains("Ran 2 commands");
            signs.any(|sign| sign.accesskit_node().label().is_some_and(|label| label.ends_with(opens)))
        });
        window.press("Ran 2 commands");
    }
    window.see("echo one");
}

#[test]
fn a_person_takes_a_prompt_back_and_forks() {
    let Some(core) = Core::start("back") else { return };
    core.conversation("Take it back", "The first words");
    let mut window = core.window();
    window.click("Take it back");
    window.gone("Stop");
    window.click("Fork from here");
    window.click("Fork into a new conversation");
    // The copy opens by itself, and has the same buttons: its name is then over it too.
    window.until("the copy", |window| window.query_all_by_label("Take it back (fork)").count() == 2);
    window.click("Edit and send again from here");
    window.until("the prompt in the field", |window| {
        window.get_by_role(Role::MultilineTextInput).value().is_some_and(|text| text.contains("The first words"))
    });
}

#[test]
fn a_person_reads_what_a_turn_took_and_goes_back_to_a_prompt() {
    let Some(core) = Core::paced("rail", 1) else { return };
    let long: String = (1..=80).map(|line| format!("Line {line} of the first prompt\n")).collect();
    core.conversation("Go back up", &long);
    let mut window = core.window();
    window.click("Go back up");
    window.until("the end of the turn", |window| window.query_all_by_label_contains("Worked for").count() > 0);
    window.ask("The second prompt");
    window.until("two answers", |window| window.query_all_by_label_contains("input tokens").count() > 0);
    window.see("Go to message 2: The second prompt");
    let first = window.mark(1, 2).unwrap().center();
    window.points(first, None);
    window.see("Go to message 1: Line 1 of the first prompt");
    // Released beside the column, it goes nowhere.
    window.points(first, Some(true));
    window.points(first + vec2(400.0, 0.0), Some(false));
    window.wait();
    assert!(window.harness.query_all_by_label("The second prompt").next().is_some(), "it went to the first one");
    window.points(first, Some(true));
    window.points(first, Some(false));
    window.until("the first prompt again", |window| window.query_all_by_label("The second prompt").next().is_none());
    // Held for long without a move, which draws nothing until it is released.
    let second = window.mark(2, 2).unwrap().center();
    window.points(second, Some(true));
    window.harness.input_mut().time = Some(window.harness.ctx.input(|input| input.time) + 3.0);
    let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
    window.harness.event(Event::PointerButton { pos: second, button, pressed: false, modifiers });
    window.harness.step();
    window.harness.input_mut().time = None;
    window.until("the second one", |window| window.query_all_by_label("The second prompt").next().is_some());
}

/// By what reads the screen aloud, by the keyboard, and by a finger that rests there before it moves.
#[test]
fn the_marks_lead_to_a_prompt_without_a_mouse() {
    let Some(core) = Core::paced("rail-by-hand", 0) else { return };
    let road: String = (1..=200).map(|mile| format!("Mile {mile} along the river.  ")).collect();
    let id = core.conversation("Go back up", &format!("Ride 1\n/say {road}"));
    core.rests(id);
    for ride in 2..=4 {
        core.goes_on(id, &format!("Ride {ride}\n/say {road}"));
    }
    let mut window = core.window();
    window.click("Go back up");
    // It opens at the first answer that nobody read.
    window.follow("7 new messages");
    window.see("Go to message 4: Ride 4");
    let arrives = |window: &mut Window, ride: &str| {
        window
            .until(ride, |window| window.query_all(By::new().role(Role::Label).label_contains(ride)).next().is_some());
    };
    window.wait();
    column(&window).click_accesskit();
    arrives(&mut window, "Ride 4");

    column(&window).focus();
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.key(Modifiers::NONE, Key::ArrowUp);
    window.see("Go to message 2: Ride 2");
    window.key(Modifiers::NONE, Key::Enter);
    arrives(&mut window, "Ride 2");

    let [from, to] = [1, 3].map(|ride| window.mark(ride, 4).unwrap().center());
    window.touch(TouchPhase::Start, from);
    window.harness.run_steps(12);
    window.see("Go to message 1: Ride 1");
    window.touch(TouchPhase::Move, to);
    window.see("Go to message 3: Ride 3");
    window.touch(TouchPhase::End, to);
    arrives(&mut window, "Ride 3");

    // Escape takes the keyboard off them, and the agent goes on.
    window.write("Ride 5\n/pause 60000\n/say The end");
    window.see("Stop");
    column(&window).focus();
    window.harness.run_steps(2);
    window.key(Modifiers::NONE, Key::Escape);
    window.wait();
    assert!(!column(&window).is_focused());
    window.see("Stop");
}

#[test]
fn a_person_follows_a_team() {
    let Some(core) = Core::start("team") else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn Count_the_station --title Station\nI wait for it");
    let mut window = core.window();
    window.click("Count the bikes");
    // It is done, its letter came, and its card stays where it was given the work.
    window.see("Received from Station");
    window.until("the end of both turns", |window| window.query_all_by_label_contains("Worked for").count() == 2);
    // What was said since then pushed the card up.
    window.key(Modifiers::NONE, Key::PageUp);
    window.press("Station: Done");
    window.gone("Received from Station");
    window.see("Count_the_station");
    window.key(Modifiers::ALT, Key::ArrowLeft);
    // The card of the team comes a moment after what was said, and moves what is under it.
    window.see("Station: Done");
    window.click("Received from Station");
    window.gone("Received from Station");
}

#[test]
fn subagents_fold_with_the_chip_that_shows_them() {
    let Some(core) = Core::paced("fold", 60) else { return };
    core.conversation("Count the bikes", "/run boite delegate spawn Count_the_station --title Station\nI wait for it");
    let mut window = core.window();
    window.click("1 subagent at work");
    window.see("Station");
    window.gone("1 subagent at work");
    window.gone("Station");
}

#[test]
fn the_wave_of_a_turn_stays_where_it_is_when_the_turn_ends() {
    let Some(core) = Core::paced("settles", 1) else { return };
    core.conversation("One command", "/tool one\nIt is done");
    let mut window = core.window();
    window.click("One command");
    window.see("Worked for");
    window.switch("Wave");
    let many: String = (0..40).map(|nth| format!("/tool {nth}\n")).collect();
    core.conversation("Forty commands", &format!("/slow 60\n{many}They are done"));
    window.click("Forty commands");
    // Until then the wave on screen is the one of the other conversation.
    window.until("its prompt", |window| window.query_all_by_label_contains("/slow 60").next().is_some());
    let wave = |window: &Harness<App>| {
        let wave = window.query_by_role_and_label(Role::Slider, "The work of this turn")?.rect();
        Some((wave.width(), wave.right_center()))
    };
    let (mut wide, mut over) = (0.0_f32, 0);
    let start = Instant::now();
    while over < 12 {
        assert!(start.elapsed() < STUCK, "the turn never ends");
        if let Some((width, end)) = wave(&window.harness) {
            // Nothing but the dot of what comes next may go.
            assert!(width >= wide - 8.0, "it went from {wide} to {width}");
            wide = wide.max(width);
            // Whoever points at its end points at marks that come and go.
            window.harness.event(Event::PointerMoved(end - vec2(1.0, 0.0)));
        }
        let ended = window.harness.query_by_label("Stop").is_none();
        over += usize::from(wide > 150.0 && ended);
        let _ = window.woken.recv_timeout(Duration::from_millis(20));
        window.harness.step();
    }
    assert!(wave(&window.harness).is_some(), "it is still there");
}

#[test]
fn what_a_person_adds_to_a_turn_goes_over_its_wave() {
    let Some(core) = Core::paced("added", 1) else { return };
    core.conversation("One command", "/tool one\nIt is done");
    let mut window = core.window();
    window.click("One command");
    window.see("Worked for");
    window.switch("Wave");
    let thread =
        core.conversation("Two commands", "/tool one\nHalf of it is done\n/pause 4000\n/tool two\n/pause 1500");
    window.click("Two commands");
    window.until("its first words", |window| window.query_by_label("Half of it is done").is_some());
    let turn = core.call::<threads::Get>(json!({ "threadId": thread })).read().unwrap().shown.turns[0].id;
    core.call::<Steer>(json!({
        "threadId": thread, "turnId": turn, "prompt": "Take the long way", "clientRequestId": "added",
    }));
    // The agent says it again.
    let added = |window: &Harness<App>| {
        let all = window.query_all_by_label("Take the long way").map(|said| said.rect());
        all.min_by(|one, other| one.top().total_cmp(&other.top()))
    };
    window.until("what was added", |window| added(window).is_some());
    let wave = |window: &Harness<App>| {
        window.query_by_role_and_label(Role::Slider, "The work of this turn").map(|wave| wave.rect().top())
    };
    window.until("the wave under it", |window| {
        added(window).zip(wave(window)).is_some_and(|(added, wave)| added.bottom() < wave)
    });
    window.gone("Stop");
    window.wait();
    let wave = wave(&window.harness);
    assert!(added(&window.harness).unwrap().bottom() < wave.unwrap(), "it stays under it at its end");
    let ends = window.harness.query_all_by_label_contains("Ran 2 commands").map(|said| said.rect().top()).next();
    assert!(ends > wave, "its words are under it: {ends:?}, {wave:?}");
    // What was done opens under it, in view.
    window.press("Ran 2 commands");
    window.wait();
    let steps = window.harness.get_by_label_contains("echo two two").rect();
    assert!(steps.bottom() < window.harness.ctx.content_rect().bottom() - 60.0, "{steps:?}");
}

#[test]
fn a_turn_told_by_its_wave_leaves_its_picture_where_it_was_and_nothing_else_under_its_answer() {
    let Some(core) = Core::paced("bare", 1) else { return };
    image::RgbImage::from_pixel(200, 60, image::Rgb([40, 90, 160])).save(core.folder.join("site/street.png")).unwrap();
    core.conversation("The street", "/show diff\n/run boite attach street.png\n/tool ok\nIt is all repaired.");
    let mut window = core.window();
    window.click("The street");
    window.see("Worked for");
    window.switch("Wave");
    window.until("the wave", |window| window.query_by_role_and_label(Role::Slider, "The work of this turn").is_some());
    let picture = |window: &Harness<App>| {
        let all: Vec<_> = window.query_all_by_role_and_label(Role::Button, "street.png").collect();
        if let [one] = &*all { Some(one.rect()) } else { None }
    };
    window.until("its picture, whole", |window| picture(window).is_some_and(|place| place.width() == 200.0));
    window.wait();
    assert_eq!(picture(&window.harness).map(|place| place.width()), Some(200.0));
    let answer = window.harness.get_by_label("It is all repaired.").rect();
    let under = |node: &Node| {
        let place = node.rect();
        place.top() > answer.bottom() && place.left() >= answer.left() - 1.0 && place.height() > 60.0
    };
    let cards: Vec<_> = window.harness.query_all_by_role(Role::Button).filter(under).map(|node| node.rect()).collect();
    assert!(cards.is_empty(), "{cards:?}");
}
