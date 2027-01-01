//! How long a frame takes, in what a person does all day. A measure and not a check, to run alone:
//! `cargo test --release -p boite-app -p boite-cli speed -- --ignored --nocapture`

use super::{Core, Window, written::text_of};
use api::{
    ThreadId,
    turns::{self, StartParams},
};
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, TouchPhase, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;
use std::time::{Duration, Instant};

const TURNS: usize = 300;
const ANSWER: &str = "/think The stations first.\n/tool read\n/tool count\n## What changes\n\nThe map reads **forty stations** \
and shows *thirty-eight*, see `src/app.ts`.\n\n1. The page waits for the map.\n2. A closed station stays grey.\n\n\
| Station | Racks |\n| --- | ---: |\n| North | 24 |\n| Quay | 31 |\n\n```ts\nexport function open(all: Station[]) {\n  \
return all.filter((one) => one.racks > 0);\n}\n```\n\nThe hours come from the city, and not from us.";

impl Core {
    /// Says it in a conversation, and waits for the end of the answer.
    pub(super) fn goes_on(&self, thread: ThreadId, prompt: &str) {
        let params = serde_json::json!({ "threadId": thread, "prompt": prompt });
        let params: StartParams = serde_json::from_value(params).unwrap();
        self.runtime.block_on(self.client.call::<turns::Start>(&params)).unwrap();
        self.rests(thread);
    }
}

/// What this thread had of a processor, in steps of a tick (4 ms here): enough to tell a slow frame from one that waited
/// for the machine, and for the mean of many.
fn worked() -> Duration {
    let read = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    Duration::from_nanos(read.split(' ').next().and_then(|spent| spent.parse().ok()).unwrap_or_default())
}

/// A frame, with the shapes that the graphics card is given.
pub(super) fn frame(window: &mut Window, taken: &mut Vec<Duration>) {
    let start = worked();
    window.harness.step();
    let output = window.harness.output();
    let shapes = window.harness.ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
    taken.push(worked() - start);
    drop(shapes);
}

pub(super) fn told(what: &str, mut taken: Vec<Duration>) {
    taken.sort();
    let at = |share: usize| taken[(taken.len() - 1) * share / 100].as_secs_f64() * 1000.0;
    let slow = taken.iter().filter(|taken| taken.as_millis() >= 8).count();
    let (count, high, most) = (taken.len(), at(99), at(100));
    let mean = taken.iter().sum::<Duration>().as_secs_f64() * 1000.0 / count as f64;
    println!("{what}: {count} frames, mean {mean:.2} ms, 99% {high:.2} ms, longest {most:.2} ms, {slow} over 8 ms");
}

#[test]
#[ignore = "a measure, not a check"]
fn speed() {
    let Some(core) = Core::paced("speed", 0) else { return };
    let long = core.conversation("The long one", ANSWER);
    core.rests(long);
    (1..TURNS).for_each(|_| core.goes_on(long, ANSWER));

    let start = Instant::now();
    let mut window = core.window();
    window.see("The long one");
    println!("start to the list: {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);

    let (start, mut taken) = (Instant::now(), Vec::new());
    window.harness.get_by_role_and_label(Role::Button, "The long one").click();
    while window.harness.query_all_by_label_contains("The hours come from the city").next().is_none() {
        frame(&mut window, &mut taken);
    }
    println!("{TURNS} turns, press to the last answer: {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);
    told("  opening", taken);

    let mut taken = Vec::new();
    for _ in 0..200 {
        window.harness.get_by_role(Role::MultilineTextInput).type_text("a");
        frame(&mut window, &mut taken);
    }
    told("a letter", taken);

    let mut taken = Vec::new();
    for _ in 0..1500 {
        window.harness.key_press(Key::PageUp);
        frame(&mut window, &mut taken);
    }
    told("a page up", taken);

    let slow = format!("/slow 20\n{}", "The stations of the centre are counted one after the other. ".repeat(300));
    for nth in 0..10 {
        core.conversation(&format!("At work {nth}"), &slow);
    }
    window.click("At work 3");
    let (start, mut taken) = (Instant::now(), Vec::new());
    while start.elapsed() < Duration::from_secs(10) {
        if window.woken.recv_timeout(Duration::from_millis(100)).is_ok() {
            window.woken.try_iter().for_each(drop);
            frame(&mut window, &mut taken);
        }
    }
    told("ten at work, for 10 s", taken);
}

/// The pages of the settings: turning to one, scrolling it, a colour that follows the pointer, and 20 s left alone.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_settings() {
    let Some(core) = Core::paced("speed-pages", 0) else { return };
    let thread = core.conversation("What this costs", ANSWER);
    core.rests(thread);
    let mut window = core.window();
    window.page("Appearance");
    let pages = ["Providers", "MCP Servers", "Limits", "Usage", "Keyboard", "Browser", "Appearance"];
    let (mut turned, mut scrolled) = (Vec::new(), Vec::new());
    for page in pages.iter().cycle().take(pages.len() * 5) {
        window.harness.get_by_role_and_label(Role::Button, page).click();
        (0..20).for_each(|_| frame(&mut window, &mut turned));
        // The page glides to its last button.
        window.harness.get_all_by_role(Role::Button).last().unwrap().scroll_to_me();
        (0..30).for_each(|_| frame(&mut window, &mut scrolled));
    }
    told("turning to a page", turned);
    told("scrolling a page", scrolled);

    window.reach("Customize colors");
    window.press("Background, ");
    let area = "Background: saturation and brightness";
    window.until(area, |window| window.query_by_role_and_label(Role::Slider, area).is_some());
    window.harness.get_by_role_and_label(Role::Slider, area).scroll_to_me();
    window.harness.run_steps(30);
    let place = window.harness.get_by_role_and_label(Role::Slider, area).rect();
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let mut taken = Vec::new();
    window.harness.event(Event::PointerMoved(place.center()));
    window.harness.event(press(place.center(), true));
    for nth in 0..200u8 {
        let at = place.lerp_inside(vec2(f32::from(nth) / 200.0, 0.5));
        window.harness.event(Event::PointerMoved(at));
        frame(&mut window, &mut taken);
    }
    window.harness.event(press(place.center(), false));
    told("a colour that changes", taken);

    left_alone(&mut window, Duration::from_secs(20));
}

/// Counts the frames that a window nobody touches asks for.
pub(super) fn left_alone(window: &mut Window, time: Duration) -> usize {
    window.wait();
    window.woken.try_iter().for_each(drop);
    // Who asked for a frame before it is not heard a second time until one is drawn.
    window.harness.step();
    let (start, before, mut frames) = (Instant::now(), worked(), 0);
    // A frame can be asked for later: the soonest of them comes at its time.
    let mut next = None::<Instant>;
    while let Some(left) = time.checked_sub(start.elapsed()) {
        let due = next.map_or(left, |at| at.saturating_duration_since(Instant::now()).min(left));
        if let Ok(delay) = window.woken.recv_timeout(due) {
            let at = Instant::now().checked_add(delay);
            next = [next, at].into_iter().flatten().min();
        } else if next.is_some_and(|at| at <= Instant::now()) {
            next = None;
            window.harness.step();
            frames += 1;
        }
    }
    let spent = (worked() - before).as_millis();
    println!("left alone for {} s: {frames} frames, {spent} ms of processor", time.as_secs());
    if frames > 0 {
        println!("asked for by {:?}", window.harness.ctx.repaint_causes());
    }
    frames
}

/// The largest file that is changed in the window: left alone, scrolled, and a letter at a time.
/// The same without the tree that a screen reader has: a window only makes it for one, and the tests always do.
fn unread(window: &mut Window, event: Option<Event>, taken: &mut Vec<Duration>) {
    let ctx = window.harness.ctx.clone();
    let mut input = window.harness.input_mut().take();
    input.events.extend(event);
    let app = window.harness.state_mut();
    let start = worked();
    let mut output = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest()));
    let shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
    taken.push(worked() - start);
    output.textures_delta.clear();
    drop(shapes);
}

/// The longest file that can be changed here, and one as long as a long file usually is.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_a_large_file() {
    let line = "let stations = all.filter((one) => one.racks > 0);\n";
    for (name, size) in [("large.ts", 2 << 20), ("long.ts", 128 << 10)] {
        let Some(core) = Core::paced(name, 0) else { return };
        core.with_file(name, line.repeat(size / line.len()).as_bytes());
        let mut window = core.reads(name);
        window.until("the file", |window| text_of(window).is_some());
        let mut taken = Vec::new();
        (0..20).for_each(|_| frame(&mut window, &mut taken));
        told(&format!("{name}, for a screen reader"), taken);

        let field = window.harness.get_by_role_and_label(Role::MultilineTextInput, "File contents");
        let place = field.rect().intersect(window.harness.ctx.content_rect()).center();
        field.focus();
        window.harness.event(Event::PointerMoved(place));
        window.harness.step();
        window.harness.ctx.disable_accesskit();
        let (unit, delta) = (MouseWheelUnit::Point, vec2(0.0, -120.0));
        let (phase, source, modifiers) = (TouchPhase::Move, MouseWheelSource::Wheel, Modifiers::NONE);
        let turned = Event::MouseWheel { unit, delta, phase, source, modifiers };
        let (key, modifiers) = (Key::Enter, Modifiers::NONE);
        let enter = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        for (what, event) in [
            ("left alone", None),
            ("scrolled", Some(turned)),
            ("a letter", Some(Event::Text("a".into()))),
            ("a new line", Some(enter.clone())),
        ] {
            let mut taken = Vec::new();
            (0..50).for_each(|_| unread(&mut window, event.clone(), &mut taken));
            told(&format!("{name}, {what}"), taken);
        }
        window.harness.ctx.enable_accesskit();
        window.see("Unsaved changes");
    }
}

/// What the window has of its computer: the pointer along the bar, a folder held over the page, the hold that leaves.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_the_bar() {
    let Some(core) = Core::paced("speed-bar", 0) else { return };
    let desk = app::Desk { frame: app::desk::bar::Frame::Ours, ..app::Desk::plain(core.folder.join("data")) };
    let mut window = super::desk::window(desk, "en");
    window.see("Settings");
    let mut taken = Vec::new();
    for nth in 0..400u16 {
        window.harness.event(Event::PointerMoved(egui::pos2(20.0 + 3.0 * f32::from(nth), 23.0)));
        frame(&mut window, &mut taken);
    }
    told("the pointer along the bar", taken);

    let held = egui::HoveredFile { path: Some(core.folder.join("site")), ..Default::default() };
    let mut taken = Vec::new();
    for nth in 0..200 {
        window.harness.input_mut().hovered_files = if nth % 20 < 10 { vec![held.clone()] } else { Vec::new() };
        frame(&mut window, &mut taken);
    }
    told("a folder held, then away", taken);

    let mut taken = Vec::new();
    for nth in 0..200 {
        window.harness.event(Event::Key {
            key: Key::Q,
            physical_key: None,
            pressed: nth % 20 < 10,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        });
        frame(&mut window, &mut taken);
    }
    told("the hold, then not", taken);
}

/// What this process holds, in megabytes: the window and its test.
pub(super) fn held() -> u64 {
    let read = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    read.split(' ').nth(1).and_then(|pages| pages.parse::<u64>().ok()).unwrap_or_default() / 256
}

/// Words that are found in a long conversation that failed, with the card that says so: all that this can show at once.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_what_is_found() {
    let Some(core) = Core::paced("speed-found", 0) else { return };
    let long = core.conversation("The long one", ANSWER);
    core.rests(long);
    (1..100).for_each(|_| core.goes_on(long, ANSWER));
    let mut window = core.window();
    window.click("The long one");
    window.see("The hours come from the city");
    window.wait();
    println!("closed: {} MB", held());
    left_alone(&mut window, Duration::from_secs(20));

    window.key(Modifiers::COMMAND, Key::F);
    window.see("Find in conversation");
    let mut taken = Vec::new();
    for letter in "station".chars() {
        window.harness.event(Event::Text(letter.into()));
        (0..5).for_each(|_| frame(&mut window, &mut taken));
    }
    told("a letter looked for", taken);
    let mut taken = Vec::new();
    for _ in 0..200 {
        window.harness.key_press(Key::Enter);
        frame(&mut window, &mut taken);
    }
    told("the next place", taken);
    window.key(Modifiers::NONE, Key::ArrowDown);
    core.conversation("Breaks", "/fail The oven is cold");
    window.see("Failed");
    window.wait();
    println!("open: {} MB", held());
    left_alone(&mut window, Duration::from_secs(20));
}

/// A window whose edge is pulled, then one that goes to a screen of another scale and back, on a long conversation.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_another_size() {
    let Some(core) = Core::paced("speed-size", 0) else { return };
    let long = core.conversation("The long one", ANSWER);
    core.rests(long);
    (1..60).for_each(|_| core.goes_on(long, ANSWER));
    let mut window = core.window();
    window.click("The long one");
    window.see("The hours come from the city");
    window.wait();
    for (what, sides) in [("wider and narrower", [6.0, 0.0]), ("higher and lower", [0.0, 6.0])] {
        let mut taken = Vec::new();
        for nth in 0..200_u8 {
            let by = f32::from(nth.min(200 - nth));
            window.harness.set_size(vec2(1500.0 + sides[0] * by, 900.0 + sides[1] * by));
            frame(&mut window, &mut taken);
        }
        told(what, taken);
    }
    let (mut first, mut after) = (Vec::new(), Vec::new());
    for nth in 0..20_u8 {
        window.harness.set_pixels_per_point(if nth % 2 == 0 { 1.25 } else { 1.0 });
        frame(&mut window, &mut first);
        (0..5).for_each(|_| frame(&mut window, &mut after));
    }
    told("the first at another scale", first);
    told("the next ones", after);
}
