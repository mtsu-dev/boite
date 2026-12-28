//! A person who does anything at all, for a minute: keys, clicks, the wheel, sizes, texts, while the core has
//! conversations come, answer and go. Nothing breaks, no frame is black or another one for an instant, none is slow, and
//! once they are gone the window rests. To run alone:
//! `BOITE_WALK=<seed> cargo test --release -p boite-app -p boite-cli a_minute_of_anything -- --ignored --nocapture`

use super::{
    Core, Window,
    eyes::Seen,
    speed,
    stable::{by_day, light},
};
use api::{
    ThreadId,
    threads::{Archive, Remove},
    turns::Start,
};
use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, TouchPhase, ViewportId,
    accesskit::Role, pos2, vec2,
};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;
use std::{
    collections::VecDeque,
    env,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LASTS: Duration = Duration::from_secs(60);
const SLOW: Duration = Duration::from_millis(100);
/// What leaves this computer, or changes it. The core of a test is real.
const NEVER: [&str; 22] = [
    "install",
    "update",
    "download",
    "sign in",
    "sign-in",
    "log in",
    "report",
    "share",
    "send feedback",
    "connect",
    "pair",
    "publish",
    "count",
    "statistics",
    "telemetry",
    "restart",
    "browser",
    "import",
    "choose a folder",
    "folder of mine",
    "attach",
    "export",
];
const PROMPTS: [&str; 9] = [
    "Bread",
    "/slow 30\nThe stations of the centre are counted one after the other, and those of the port too.",
    "/think Which one\n/tool read\n/tool count\n## What changes\n\n| A | B |\n| --- | ---: |\n| 1 | 2 |\n\n```rs\nfn a() {}\n```",
    "/fail\nNo",
    "/tool read\n/slow 60\n- one\n- two\n  - three\n\n> said",
    "/allow ls\nDone",
    "/ask Which?\nThat one",
    "/leave 2000 the oven\nIt is on",
    "/slow 5\n**a** `b` [c](https://example.com) $x^2$ ~~d~~ 🚲 été",
];
const TEXTS: [&str; 8] = [
    "",
    "a",
    "é\u{301}\u{200d}👩‍👩‍👧‍👦🇫🇷",
    "\u{202e}שלום العربية\u{202c}",
    "one\r\ntwo\rthree\n\n\n",
    "\u{0}\u{7}\u{1b}[31m\u{feff}",
    "```\n| a |\n<b>&amp;</b> [x](y) $$\\frac{1}{",
    "/ @ # ! \\ \" ' ` ~",
];
const KEYS: [Key; 20] = [
    Key::Tab,
    Key::Enter,
    Key::Escape,
    Key::Escape,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::PageUp,
    Key::PageDown,
    Key::Home,
    Key::End,
    Key::Backspace,
    Key::Delete,
    Key::Space,
    Key::A,
    Key::F2,
    Key::Z,
    Key::X,
    Key::Backslash,
];
const CHORDS: [Key; 18] = [
    Key::K,
    Key::N,
    Key::F,
    Key::B,
    Key::J,
    Key::Comma,
    Key::A,
    Key::Z,
    Key::Plus,
    Key::Minus,
    Key::Num0,
    Key::Num1,
    Key::Num2,
    Key::W,
    Key::T,
    Key::Tab,
    Key::Backspace,
    Key::E,
];
const SIZES: [[f32; 2]; 9] = [
    [1280.0, 800.0],
    [2388.0, 1347.0],
    [3840.0, 2160.0],
    [880.0, 560.0],
    [320.0, 200.0],
    [40.0, 30.0],
    [1.0, 1.0],
    [5000.0, 300.0],
    [300.0, 3000.0],
];

/// The same numbers again for the same seed.
struct Chance(u64);

impl Chance {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % most.max(1)
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    fn part(&mut self) -> f32 {
        self.below(1000) as f32 / 1000.0
    }
}

/// What was done last, said when the window breaks.
struct Trail(u64, VecDeque<String>);

impl Trail {
    fn does(&mut self, what: String) {
        if self.1.len() == 25 {
            self.1.pop_front();
        }
        self.1.push_back(what);
    }

    fn last(&self) -> &str {
        self.1.back().map_or("", String::as_str)
    }
}

impl Drop for Trail {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!(
                "WALK seed {} broke after:\n  {}",
                self.0,
                self.1.iter().cloned().collect::<Vec<_>>().join("\n  ")
            );
        }
    }
}

fn is_left(name: &str) -> bool {
    let name = name.to_lowercase();
    NEVER.iter().any(|never| name.contains(never))
}

/// Something that can be pressed and is on screen, by its name.
fn target(window: &Window, chance: &mut Chance) -> Option<(String, Rect)> {
    let screen = window.harness.ctx.content_rect();
    let all: Vec<_> =
        [Role::Button, Role::MenuItem, Role::CheckBox, Role::Switch, Role::Tab, Role::ComboBox, Role::Link]
            .into_iter()
            .flat_map(|role| window.harness.query_all_by_role(role))
            .map(|node| (node.accesskit_node().label().unwrap_or_default(), node.rect()))
            .filter(|(name, place)| !name.is_empty() && screen.contains(place.center()) && !is_left(name))
            .collect();
    (!all.is_empty()).then(|| all[chance.below(all.len())].clone())
}

fn pointer(window: &Window, pos: Pos2, button: PointerButton) {
    window.harness.event(Event::PointerMoved(pos));
    for pressed in [true, false] {
        window.harness.event(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
    }
}

fn gesture(core: &Core, window: &mut Window, chance: &mut Chance, all: &mut Vec<ThreadId>, trail: &mut Trail) {
    let screen = window.harness.ctx.content_rect();
    let any = |chance: &mut Chance| pos2(chance.part() * screen.width(), chance.part() * screen.height());
    match chance.below(100) {
        0..32 => {
            let Some((name, place)) = target(window, chance) else { return };
            trail.does(format!("press {name:?}"));
            pointer(window, place.center(), PointerButton::Primary);
        }
        32..38 => {
            let at = any(chance);
            trail.does(format!("second button at {at:?}"));
            pointer(window, at, PointerButton::Secondary);
        }
        38..43 => {
            let (from, to) = (any(chance), any(chance));
            trail.does(format!("drag {from:?} to {to:?}"));
            let press = |pos, pressed| {
                let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
                window.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
            };
            window.harness.event(Event::PointerMoved(from));
            press(from, true);
            window.harness.event(Event::PointerMoved(from.lerp(to, 0.5)));
            window.harness.event(Event::PointerMoved(to));
            press(to, false);
        }
        43..55 => {
            let (at, by) = (any(chance), (chance.part() - 0.5) * 4000.0);
            trail.does(format!("wheel {by} at {at:?}"));
            window.harness.event(Event::PointerMoved(at));
            window.harness.event(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, by),
                source: MouseWheelSource::Wheel,
                phase: TouchPhase::Move,
                modifiers: Modifiers::NONE,
            });
        }
        55..67 => {
            let (key, with) = (chance.one(&KEYS), chance.one(&[Modifiers::NONE, Modifiers::NONE, Modifiers::SHIFT]));
            trail.does(format!("key {with:?} {key:?}"));
            window.harness.key_press_modifiers(with, key);
        }
        67..73 => {
            let key = chance.one(&CHORDS);
            trail.does(format!("command {key:?}"));
            window.harness.key_press_modifiers(Modifiers::COMMAND, key);
        }
        73..80 => {
            let text = match chance.below(12) {
                0 => "The stations of the centre. ".repeat(9000),
                1 => "x".repeat(40_000),
                _ => chance.one(&TEXTS).to_string(),
            };
            trail.does(format!("paste {} bytes", text.len()));
            window.harness.event(if chance.below(2) == 0 { Event::Paste(text) } else { Event::Text(text) });
        }
        80..85 => {
            let [wide, tall] = chance.one(&SIZES);
            let scale = chance.one(&[1.0, 1.0, 1.5, 2.0]);
            trail.does(format!("size {wide} x {tall} at {scale}"));
            window.harness.set_size(vec2(wide, tall));
            let root = window.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default();
            root.native_pixels_per_point = Some(scale);
        }
        85..87 => {
            let focused = chance.below(2) == 0;
            trail.does(format!("focus {focused}"));
            window.harness.event(Event::WindowFocused(focused));
        }
        87..93 => {
            let prompt = chance.one(&PROMPTS);
            trail.does(format!("a new conversation: {prompt:?}"));
            all.push(core.conversation(&format!("Walk {}", all.len()), prompt));
        }
        93..96 if !all.is_empty() => {
            let (thread, prompt) = (chance.one(all), chance.one(&PROMPTS));
            trail.does("another prompt from elsewhere".into());
            let said = serde_json::from_value(json!({ "threadId": thread, "prompt": prompt })).unwrap();
            drop(core.runtime.block_on(core.client.call::<Start>(&said)));
        }
        96..98 if !all.is_empty() => {
            let thread = all.swap_remove(chance.below(all.len()));
            trail.does("a conversation is erased elsewhere".into());
            let gone = serde_json::from_value(json!({ "threadId": thread })).unwrap();
            drop(core.runtime.block_on(core.client.call::<Remove>(&gone)));
        }
        _ if !all.is_empty() => {
            let (thread, archived) = (chance.one(all), chance.below(2) == 0);
            trail.does(format!("archived elsewhere: {archived}"));
            let put = serde_json::from_value(json!({ "threadId": thread, "archived": archived })).unwrap();
            drop(core.runtime.block_on(core.client.call::<Archive>(&put)));
        }
        _ => {}
    }
}

#[test]
#[ignore = "a minute long, and another walk each time"]
fn a_minute_of_anything() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64;
    let seed = env::var("BOITE_WALK").ok().and_then(|seed| seed.parse().ok()).unwrap_or(now % 1_000_000).max(1);
    println!("WALK seed {seed}");
    let Some(core) = Core::among(&format!("walk-{seed}"), 0, light) else { return };
    let (mut chance, mut trail) = (Chance(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1), Trail(seed, VecDeque::new()));
    let mut all = vec![core.conversation("Walk 0", PROMPTS[2])];
    let mut window = by_day(&core);
    // The window draws a box for a letter that no font has, where the harness would break.
    window.harness.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    window.see("Walk 0");
    let mut seen: VecDeque<(Seen, Rect)> = VecDeque::new();
    let (start, mut steps, mut frames) = (Instant::now(), 0, 0);
    let (mut slow, mut flashes, mut holes) = (Vec::new(), Vec::new(), Vec::new());
    let mut quarter = 1;
    while start.elapsed() < LASTS {
        gesture(&core, &mut window, &mut chance, &mut all, &mut trail);
        steps += 1;
        for _ in 0..3 {
            window.woken.try_iter().for_each(drop);
            let mut taken = Vec::new();
            speed::frame(&mut window, &mut taken);
            frames += 1;
            if taken[0] > SLOW {
                slow.push(format!("{} ms after {}", taken[0].as_millis(), trail.last()));
            }
            let now = (Seen::of(&window), window.harness.ctx.content_rect());
            if now.1.width() > 100.0 && !now.0.is_whole() {
                holes.push(format!("step {steps} after {}", trail.last()));
            }
            seen.push_back(now);
            if seen.len() > 3 {
                seen.pop_front();
            }
            if let [one, two, three] = seen.make_contiguous()
                && one.1 == two.1
                && two.1 == three.1
                && two.0.apart(&one.0) > 0.5
                && two.0.apart(&three.0) > 0.5
                && one.0.apart(&three.0) < 0.1
            {
                flashes.push(format!("step {steps} after {}", trail.last()));
            }
        }
        if start.elapsed() > LASTS * quarter / 4 {
            let textures = window.harness.ctx.tex_manager();
            let textures = textures.read();
            let bytes: usize = textures.allocated().map(|(_, one)| one.bytes_used()).sum();
            println!(
                "WALK {seed} quarter {quarter}: {steps} steps, {frames} frames, {} MB, {} textures of {} MB, {} conversations",
                speed::held(),
                textures.num_allocated(),
                bytes >> 20,
                all.len()
            );
            quarter += 1;
        }
    }
    for (what, all) in [("slow", &slow), ("flash", &flashes), ("hole", &holes)] {
        println!(
            "WALK {seed} {what}: {}\n  {}",
            all.len(),
            all.iter().take(25).cloned().collect::<Vec<_>>().join("\n  ")
        );
    }
    // All is over: what is open closes, and what runs ends.
    window.harness.set_size(vec2(1280.0, 800.0));
    window.harness.event(Event::PointerGone);
    window.harness.step();
    for thread in all.drain(..) {
        let gone = serde_json::from_value(json!({ "threadId": thread })).unwrap();
        drop(core.runtime.block_on(core.client.call::<Remove>(&gone)));
    }
    for _ in 0..4 {
        window.key(Modifiers::NONE, Key::Escape);
    }
    window.wait();
    let rest = speed::left_alone(&mut window, Duration::from_secs(8));
    println!("WALK {seed} at rest: {rest} frames in 8 s");
    assert!(holes.is_empty() && flashes.is_empty() && slow.is_empty(), "see what is above");
    assert!(rest < 20, "something never rests");
}
