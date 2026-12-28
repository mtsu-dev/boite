//! How long a frame takes with the largest things that a person can have in their window, as large as the window of a
//! large screen. A measure and not a check, to run alone:
//! `cargo test --release -p boite-app -p boite-cli heavy -- --ignored --nocapture`

use super::{
    Core, Window,
    speed::{frame, told},
};
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, pos2, vec2};
use egui_kittest::kittest::Queryable;
use std::{
    fmt::Write,
    time::{Duration, Instant},
};

const LARGE: egui::Vec2 = vec2(2388.0, 1347.0);

fn wheel(window: &mut Window, down: f32) {
    let (unit, phase, source) = (MouseWheelUnit::Point, TouchPhase::Move, MouseWheelSource::Wheel);
    let modifiers = Modifiers::NONE;
    window.harness.event(Event::PointerMoved(pos2(1200.0, 600.0)));
    window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, down), phase, source, modifiers });
}

/// Opens the conversation, frame by frame, until these words are there.
fn opens(window: &mut Window, title: &str, words: &str) -> Vec<Duration> {
    window.see(title);
    window.harness.get_all_by_label(title).next().unwrap().click();
    let (start, mut taken) = (Instant::now(), Vec::new());
    while window.harness.query_all_by_label_contains(words).next().is_none() {
        frame(window, &mut taken);
        assert!(start.elapsed() < Duration::from_secs(60), "{words} never came");
    }
    taken
}

/// What is done with something large: it is scrolled, a letter is written, a word is looked for, the window grows.
fn uses(window: &mut Window, what: &str) {
    for (does, by) in [("up", 300.0), ("down", -300.0)] {
        let mut taken = Vec::new();
        for _ in 0..200 {
            wheel(window, by);
            frame(window, &mut taken);
        }
        told(&format!("{what}, {does}"), taken);
    }
    let mut taken = Vec::new();
    for nth in 0..20u8 {
        window.harness.set_size(LARGE - vec2(f32::from(nth % 5) * 40.0, 0.0));
        frame(window, &mut taken);
    }
    told(&format!("{what}, a window that is resized"), taken);
    window.harness.set_size(LARGE);
    window.key(Modifiers::COMMAND, Key::F);
    window.see("Find in conversation");
    let mut taken = Vec::new();
    for letter in ["e", " ", "1"] {
        window.harness.event(Event::Text(letter.into()));
        (0..5).for_each(|_| frame(window, &mut taken));
    }
    told(&format!("{what}, a letter looked for"), taken);
    window.key(Modifiers::NONE, Key::Escape);
}

#[test]
#[ignore = "a measure, not a check"]
fn heavy_table() {
    // A page has 128 KB of a message: the last rows do not come.
    let Some(core) = Core::paced("heavy-table", 0) else { return };
    let mut table = String::from("| Station | Racks | Said |\n| --- | ---: | --- |\n");
    for nth in 0..5000 {
        writeln!(table, "| Station {nth} | {} | the one near the port, see `src/{nth}.ts` |", nth % 40).unwrap();
    }
    let long = core.conversation("A long table", &format!("{table}\nThat is the last of them."));
    core.rests(long);
    let mut window = core.window();
    window.harness.set_size(LARGE);
    told("a table of 5,000 rows, opened", opens(&mut window, "A long table", "Station 3"));
    uses(&mut window, "a table of 5,000 rows");
}

#[test]
#[ignore = "a measure, not a check"]
fn heavy_answer() {
    let Some(core) = Core::paced("heavy-answer", 0) else { return };
    let long = core.conversation("A long answer", &format!("{}\n\nThat is all.", "every here be 1 e ".repeat(12_000)));
    core.rests(long);
    let mut window = core.window();
    window.harness.set_size(LARGE);
    told("an answer of 200 KB, opened", opens(&mut window, "A long answer", "every here be"));
    uses(&mut window, "an answer of 200 KB");
}

/// What a program printed, pasted whole in the box where a person writes.
#[test]
#[ignore = "a measure, not a check"]
fn heavy_box() {
    let Some(core) = Core::paced("heavy-box", 0) else { return };
    core.rests(core.conversation("A short one", "Bread"));
    let mut window = core.window();
    window.harness.set_size(LARGE);
    window.click("A short one");
    window.wait();
    let printed: String =
        (0..4000).map(|nth| format!("12:04:{:02} station {nth} answered in {} ms\n", nth % 60, nth % 97)).collect();
    for share in [10, 1] {
        let text = &printed[..printed.len() / share];
        let what = format!("{} KB in the box", text.len() / 1000);
        let mut taken = Vec::new();
        window.key(Modifiers::COMMAND, Key::A);
        window.harness.event(Event::Paste(text.into()));
        (0..3).for_each(|_| frame(&mut window, &mut taken));
        told(&format!("{what}, pasted"), taken);
        let mut taken = Vec::new();
        (0..100).for_each(|_| frame(&mut window, &mut taken));
        told(&format!("{what}, nothing done"), taken);
        let mut taken = Vec::new();
        for _ in 0..60 {
            window.harness.event(Event::Text("a".into()));
            frame(&mut window, &mut taken);
        }
        told(&format!("{what}, a letter"), taken);
    }
}

#[test]
#[ignore = "a measure, not a check"]
fn heavy_changes() {
    let Some(core) = Core::paced("heavy-changes", 0) else { return };
    let lines: String =
        (0..45_000).map(|nth| format!("let station_{nth} = read(all, {nth}); // near the port\n")).collect();
    core.write("large.ts", &lines);
    core.commits();
    core.write("large.ts", &lines.replace("7)", "8)"));
    core.conversation("Large changes", "Look at it");
    let mut window = core.window();
    window.harness.set_size(LARGE);
    window.click("Large changes");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    let (start, mut taken) = (Instant::now(), Vec::new());
    while start.elapsed() < Duration::from_secs(12) {
        frame(&mut window, &mut taken);
        std::thread::sleep(Duration::from_millis(5));
    }
    told("2 MB of changes, opened", taken);
    let open = window.harness.query_all_by_label_contains("near the port").count();
    println!("  lines in sight: {open}");
    for (does, by) in [("down", -600.0), ("up", 600.0)] {
        let mut taken = Vec::new();
        for _ in 0..200 {
            wheel(&mut window, by);
            window.harness.event(Event::PointerMoved(pos2(2100.0, 700.0)));
            frame(&mut window, &mut taken);
        }
        told(&format!("2 MB of changes, {does}"), taken);
    }
}

#[test]
#[ignore = "a measure, not a check"]
fn heavy_crowd() {
    let Some(core) = Core::paced("heavy-crowd", 0) else { return };
    let slow = format!("/slow 200\n{}", "The stations of the centre are counted one after the other. ".repeat(200));
    for nth in 0..200 {
        core.conversation(&format!("At work {nth}"), &slow);
    }
    let mut window = core.window();
    window.harness.set_size(LARGE);
    window.see("At work 199");
    window.harness.get_all_by_label("At work 199").next().unwrap().click();
    let (start, mut taken) = (Instant::now(), Vec::new());
    while start.elapsed() < Duration::from_secs(15) {
        if window.woken.recv_timeout(Duration::from_millis(100)).is_ok() {
            window.woken.try_iter().for_each(drop);
            frame(&mut window, &mut taken);
        }
    }
    told("two hundred at work, for 15 s", taken);
    let mut taken = Vec::new();
    for _ in 0..100 {
        window.harness.event(Event::Text("a".into()));
        frame(&mut window, &mut taken);
    }
    told("two hundred at work, a letter", taken);
}
