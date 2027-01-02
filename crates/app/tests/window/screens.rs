//! The screen that an agent's program has on BoiteOS, which a person watches and takes the mouse and the keyboard of. The
//! test is the system: it says which programs run, shows a picture of one, and hears what the person does.

use super::{Core, STUCK, Window, speed::left_alone};
use api::ThreadId;
use app::App;
use egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, TouchPhase, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Cursor, Write},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{Receiver, channel},
    },
    thread,
    time::Instant,
};

struct System {
    /// Where the core hears which programs run.
    watch: UnixStream,
    /// The same each time it calls again.
    watched: Receiver<UnixStream>,
    /// Whether it shows nothing either.
    is_away: Arc<AtomicBool>,
    /// What was done to them, each line as the core wrote it.
    heard: Arc<Mutex<Vec<Value>>>,
}

fn says(mut line: &UnixStream, what: &Value) {
    writeln!(line, "{what}").unwrap();
}

/// A screen of 640 by 360 whose picture is half as large, and never changes.
fn films(line: &UnixStream, color: [u8; 3]) {
    let mut picture = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(320, 180, image::Rgb(color)).write_to(&mut picture, image::ImageFormat::Jpeg).unwrap();
    let picture = picture.into_inner();
    says(
        line,
        &json!({ "viewing": { "v": 1, "codec": "jpeg", "width": 320, "height": 180, "screen_width": 640,
            "screen_height": 360 } }),
    );
    says(line, &json!({ "frame": { "seq": 1, "key": true, "pts_us": 0, "bytes": picture.len() } }));
    (&*line).write_all(&picture).unwrap();
}

/// Answers the core for as long as it lives.
fn serves(listener: &UnixListener, heard: &Arc<Mutex<Vec<Value>>>, is_away: &Arc<AtomicBool>) -> Receiver<UnixStream> {
    let (watches, watched) = channel();
    let (listener, heard, is_away) = (listener.try_clone().unwrap(), heard.clone(), is_away.clone());
    thread::spawn(move || {
        for line in listener.incoming() {
            let (line, heard, watches) = (line.unwrap(), heard.clone(), watches.clone());
            let is_away = is_away.clone();
            thread::spawn(move || {
                let mut asks = BufReader::new(line.try_clone().unwrap()).lines().map_while(Result::ok);
                let asked: Value = serde_json::from_str(&asks.next().unwrap_or_default()).unwrap_or_default();
                match asked["screen"]["do"].as_str() {
                    Some("watch") => {
                        says(&line, &json!({ "watching": { "v": 1 } }));
                        let _ = watches.send(line);
                    }
                    Some("view") if is_away.load(Relaxed) => {}
                    Some("view") => {
                        films(&line, [40, 120, 200]);
                        for done in asks {
                            heard.lock().unwrap().push(serde_json::from_str(&done).unwrap());
                        }
                    }
                    _ => says(&line, &json!({ "error": "unknown op" })),
                }
            });
        }
    });
    watched
}

impl System {
    fn with_core(name: &str) -> Option<(Self, Core)> {
        let (heard, is_away, mut watched) = (Arc::default(), Arc::default(), None);
        let core = Core::among(name, 0, |home| {
            let socket = home.join("agents.sock");
            watched = Some(serves(&UnixListener::bind(&socket).unwrap(), &heard, &is_away));
            vec![("BOITEOS_AGENTS_SOCKET", socket.display().to_string()), ("BOITE_ROOT_REQUESTS", "1".into())]
        })?;
        let watched = watched.unwrap();
        let watch = watched.recv_timeout(STUCK).expect("the core calls");
        Some((Self { watch, watched, is_away, heard }, core))
    }

    /// Starts again, and says nothing before `runs`.
    fn returns(&mut self) {
        self.is_away.store(true, Relaxed);
        self.watch.shutdown(Shutdown::Both).unwrap();
        self.watch = self.watched.recv_timeout(STUCK).expect("the core calls again");
    }

    fn runs(&self, thread: ThreadId, programs: &[&str]) {
        let screen = |(at, name): (usize, &&str)| {
            json!({ "id": name, "thread": "box", "boite_thread": thread, "name": "play", "title": format!("./{name}"),
                "width": 640, "height": 360, "since_ms": 1000 - at, "held": false })
        };
        self.is_away.store(false, Relaxed);
        says(&self.watch, &json!({ "screens": programs.iter().enumerate().map(screen).collect::<Vec<_>>() }));
    }

    /// What was done since the last look, but for the moves and for the core's own sign that somebody is there.
    fn did(&self, window: &mut Window, until: &Value) -> Vec<Value> {
        let start = Instant::now();
        let mut done = Vec::new();
        while done.last() != Some(until) {
            assert!(start.elapsed() < STUCK, "{until} never came after {done:#?}");
            window.wait();
            let heard = std::mem::take(&mut *self.heard.lock().unwrap());
            let counts = |one: &Value| one["input"]["kind"] != "move" && *one != key("Shift_L", false);
            done.extend(heard.into_iter().filter(counts));
        }
        done
    }
}

fn key(name: &str, down: bool) -> Value {
    json!({ "input": { "kind": "key", "key": name, "down": down } })
}

fn button(number: u8, down: bool, (x, y): (u32, u32)) -> Value {
    json!({ "input": { "kind": "button", "button": number, "down": down, "x": x, "y": y } })
}

fn picture(window: &Harness<App>, program: &str) -> Option<Rect> {
    let name = format!("Live screen of ./{program}");
    window.query_by_role_and_label(Role::Image, &name).map(|picture| picture.rect())
}

impl Window<'_> {
    /// A key of a real keyboard, with what it writes.
    fn keyboard(&mut self, key: Key, pressed: bool, modifiers: Modifiers) {
        self.harness.event(Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers });
        self.harness.step();
    }

    fn mouse(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        for event in
            [Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]
        {
            self.harness.event(event);
        }
        self.harness.step();
    }
}

#[test]
fn a_person_watches_what_an_agent_plays_and_takes_the_hand() {
    let Some((system, core)) = System::with_core("plays") else { return };
    let thread = core.conversation("The maze", "Here");
    let mut window = core.window();
    window.click("The maze");
    window.see("Worked for");
    assert!(window.harness.query_by_label("Screen").is_none(), "nothing plays yet");

    // It comes to the front of the conversation by itself, and a hand on it does nothing.
    system.runs(thread, &["maze"]);
    window.until("its screen", |window| picture(window, "maze").is_some_and(|screen| screen.height() > 150.0));
    window.see("You are watching");
    let screen = picture(&window.harness, "maze").unwrap();
    assert!((screen.width() / screen.height() - 640.0 / 360.0).abs() < 0.02, "as wide as it is there: {screen}");
    window.mouse(screen.center(), PointerButton::Primary, true);
    window.mouse(screen.center(), PointerButton::Primary, false);
    window.wait();
    assert!(system.heard.lock().unwrap().is_empty(), "who only watches plays");
    let rests = (0..3).any(|_| left_alone(&mut window, std::time::Duration::from_secs(4)) <= 1);
    assert!(rests, "a picture that stays the same asks for frames");

    window.click("Take control");
    window.see("You have control");
    window.see("Press Escape twice to give control back.");
    // The line that says so took some of its room. A pixel of it may be less than one of the window.
    let screen = picture(&window.harness, "maze").unwrap();
    let on = |x: f32, y: f32| screen.min + vec2((x + 0.5) / 640.0, (y + 0.5) / 360.0) * screen.size();
    // A key is down for as long as it is held, and no shortcut of the window has it: this one closes a tab.
    window.keyboard(Key::ControlLeft, true, Modifiers::CTRL);
    window.keyboard(Key::W, true, Modifiers::CTRL);
    window.keyboard(Key::W, true, Modifiers::CTRL);
    window.keyboard(Key::W, false, Modifiers::CTRL);
    window.keyboard(Key::ControlLeft, false, Modifiers::NONE);
    let keys = [key("Control_L", true), key("w", true), key("w", false), key("Control_L", false)];
    assert_eq!(system.did(&mut window, &keys[3]), keys);

    let about = |said: &[Value], wanted: &[Value]| {
        assert_eq!(said.len(), wanted.len(), "{said:#?}");
        for (said, wanted) in said.iter().zip(wanted) {
            let (said, wanted) = (&said["input"], &wanted["input"]);
            assert_eq!(
                (&said["kind"], &said["button"], &said["down"]),
                (&wanted["kind"], &wanted["button"], &wanted["down"])
            );
            for side in ["x", "y", "dx", "dy"] {
                let [said, wanted] = [said, wanted].map(|one| one[side].as_i64().unwrap_or_default());
                assert!((said - wanted).abs() <= 1, "{side} is {said} and not {wanted}");
            }
        }
    };
    window.mouse(on(40.0, 30.0), PointerButton::Primary, true);
    window.mouse(on(600.0, 300.0), PointerButton::Primary, false);
    window.mouse(on(10.0, 350.0), PointerButton::Secondary, true);
    window.mouse(on(10.0, 350.0), PointerButton::Secondary, false);
    let (unit, phase, modifiers) = (MouseWheelUnit::Line, TouchPhase::Move, Modifiers::NONE);
    let source = egui::MouseWheelSource::Wheel;
    window.harness.event(Event::MouseWheel { unit, delta: vec2(0.0, -2.0), phase, source, modifiers });
    window.harness.step();
    let wheel = json!({ "input": { "kind": "scroll", "x": 10, "y": 350, "dx": 0, "dy": 2 } });
    window.keyboard(Key::Space, true, Modifiers::NONE);
    let mut did = system.did(&mut window, &key("space", true));
    did.pop();
    about(
        &did,
        &[
            button(1, true, (40, 30)),
            button(1, false, (600, 300)),
            button(3, true, (10, 350)),
            button(3, false, (10, 350)),
            wheel,
        ],
    );

    // A click elsewhere takes the keyboard back, with every key that was held, and the screen gives it again.
    window.mouse(screen.center_bottom() + vec2(0.0, 30.0), PointerButton::Primary, true);
    window.mouse(screen.center_bottom() + vec2(0.0, 30.0), PointerButton::Primary, false);
    window.see("Click the screen to type in it again.");
    system.did(&mut window, &key("space", false));
    window.mouse(on(5.0, 5.0), PointerButton::Primary, true);
    window.mouse(on(5.0, 5.0), PointerButton::Primary, false);
    window.keyboard(Key::Escape, true, Modifiers::NONE);
    window.keyboard(Key::Escape, false, Modifiers::NONE);
    window.keyboard(Key::Escape, true, Modifiers::NONE);
    window.see("You are watching");
    system.did(&mut window, &json!({ "release": true }));

    // The next one shows by itself, and its picture stays once it is over.
    system.runs(thread, &[]);
    window.see("./maze is over. The next one shows here by itself.");
    system.runs(thread, &["race"]);
    window.until("the next program", |window| picture(window, "race").is_some());
    window.see("You are watching");
    // Two at once have a tab each, the last one in front.
    system.runs(thread, &["race", "chess"]);
    window.until("the newest one", |window| picture(window, "chess").is_some());
    window.take(Role::Tab, "./race");
    window.until("the other one", |window| picture(window, "race").is_some());
    window.click("Take control");
    window.see("You have control");
    // What covers it takes the hand away from it.
    window.mouse(screen.center_bottom() + vec2(0.0, 30.0), PointerButton::Primary, true);
    window.mouse(screen.center_bottom() + vec2(0.0, 30.0), PointerButton::Primary, false);
    window.see("Click the screen to type in it again.");
    system.heard.lock().unwrap().clear();
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    system.did(&mut window, &json!({ "release": true }));
}

#[test]
fn a_hand_that_comes_once_its_panel_is_left_goes_back() {
    let Some((system, core)) = System::with_core("leaves") else { return };
    let thread = core.conversation("The maze", "Here");
    let mut window = core.window();
    window.click("The maze");
    window.see("Worked for");
    system.runs(thread, &["maze"]);
    window.until("its screen", |window| picture(window, "maze").is_some());
    core.stalled(|| {
        window.click("Take control");
        window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    });
    let release = json!({ "release": true });
    assert_eq!(system.did(&mut window, &release), [release]);
}

#[test]
fn a_program_is_neither_over_nor_live_while_nobody_knows() {
    let Some((mut system, core)) = System::with_core("unknown") else { return };
    let thread = core.conversation("The maze", "Here");
    let door = core.guarded();
    let mut window = core.window();
    window.click("The maze");
    window.see("Worked for");
    system.runs(thread, &["maze"]);
    window.until("its screen", |window| picture(window, "maze").is_some());

    // The line is cut for an instant. The picture is still the same, and the window has it anew.
    window.click("Take control");
    window.see("You have control");
    door.cuts();
    window.see("You are watching");
    window.click("Take control");
    window.see("You have control");
    window.click("Give back");

    // The system starts again: the window says so, and then shows the same program.
    let failed = "The screen does not show: BoiteOS does not answer. Boite tries again by itself.";
    system.returns();
    window.see(failed);
    system.runs(thread, &["maze"]);
    window.gone(failed);
    window.click("Take control");
    window.see("You have control");
    // It stays away. Nobody saw the program end.
    system.returns();
    window.see(failed);
    window.see("Nothing on the screen yet.");
    assert!(picture(&window.harness, "maze").is_none(), "a program that nobody knows of");

    system.runs(thread, &["race"]);
    window.click("Take control");
    window.see("You have control");
    assert!(Command::new("kill").arg(core.child.id().to_string()).status().unwrap().success());
    window.gone("You have control");
}
