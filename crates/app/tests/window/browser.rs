//! A person in the browser of a conversation, with a real Chrome that has no window, on pages this test serves.

use super::{Core, STUCK, Window, speed::left_alone};
use api::{
    threads::{Thread, ThreadStatus},
    turns,
};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::json;
use std::{
    env, fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

/// A list at the top left, which names the page by what is chosen in it.
const BIKES: &str = "<!doctype html><title>Bikes</title><style>body{margin:0}select{width:300px;height:60px}</style>\
    <select onchange='document.title=this.value'><option>None<option>One bike<option>Two bikes</select>\
    <p>Eleven at the station";

/// A text that is longer than what is copied of one.
const LONG: &str = "<!doctype html><title>Long</title><style>body{margin:0}</style>\
    <textarea style='width:300px;height:200px;caret-color:transparent' onfocus='document.title=\"Ready\"' oninput='document.title=\"Shorter\"'></textarea>\
    <script>document.querySelector('textarea').value='bike '.repeat(30000)</script>";

/// One that never rests, and says what went wrong.
const TICKS: &str = "<!doctype html><title>Ticks</title><p>0</p><script>console.error('No bikes left');\
    setInterval(()=>document.querySelector('p').textContent++,100)</script>";

/// A field that changes the address as many a search does, a place that says what the mouse does over it, and a link that
/// opens a tab.
const HAND: &str = "<!doctype html><title>Hand</title><style>body{margin:0}input,div,a{display:block;width:300px;height:60px;\
    box-sizing:border-box}input{caret-color:transparent}</style><script>\
    const did=what=>{if(!document.title.includes(what))document.title+=' '+what}</script>\
    <input oninput='document.title=this.value;history.replaceState(0,\"\")'>\
    <div onmousemove='did(event.buttons?\"dragged\":\"over\")' onmouseup='did(\"up\")'></div>\
    <a href=gone target=_blank>More bikes</a>";

/// Whether the page that takes its time still does.
static SLOW: AtomicBool = AtomicBool::new(true);
/// It is in the browser, which asks for its picture.
static CAME: AtomicBool = AtomicBool::new(false);

/// Serves the pages for as long as the test lives. Says where.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || answer(stream));
        }
    });
    address
}

fn answer(mut stream: TcpStream) {
    let mut asked = [0; 4096];
    let read = stream.read(&mut asked).unwrap_or_default();
    let is = |path: &str| asked[..read].starts_with(format!("GET /{path} ").as_bytes());
    let (code, page) = if is("gone") {
        ("404 Not Found", "<title>Gone</title>")
    } else if is("came") {
        CAME.store(true, Relaxed);
        ("404 Not Found", "")
    } else if is("long") {
        ("200 OK", LONG)
    } else if is("ticks") {
        ("200 OK", TICKS)
    } else if is("hand") {
        ("200 OK", HAND)
    } else if is("slow") {
        while SLOW.load(Relaxed) {
            thread::sleep(Duration::from_millis(5));
        }
        ("200 OK", "<title>Slow</title>It came<img src=came>")
    } else {
        ("200 OK", BIKES)
    };
    let head = format!("HTTP/1.1 {code}\r\nContent-Type: text/html\r\nConnection: close\r\n");
    let _ = write!(stream, "{head}Content-Length: {}\r\n\r\n{page}", page.len());
}

impl Window<'_> {
    /// Opens the browser of the conversation. False on a machine that has none.
    fn browses(&mut self) -> bool {
        self.click("Look at the bikes");
        self.see("Worked for");
        self.click("Panel");
        self.key(Modifiers::NONE, Key::B);
        let (page, none) = ("Open a page in this conversation's browser", "No agent browser on");
        let says = |window: &Harness<App>, text| window.query_all_by_label_contains(text).next().is_some();
        self.until("a browser or none", |window| says(window, page) || says(window, none));
        let is_there = !says(&self.harness, none);
        if !is_there {
            println!("skipped: no Chrome on this machine");
        }
        is_there
    }

    /// Writes in the field that has this name, and presses Enter.
    pub(super) fn enters(&mut self, name: &str, text: &str) {
        self.until(name, |window| window.query_by_role_and_label(Role::TextInput, name).is_some());
        self.harness.get_by_role_and_label(Role::TextInput, name).focus();
        self.harness.step();
        self.key(Modifiers::COMMAND, Key::A);
        self.harness.get_by_role_and_label(Role::TextInput, name).type_text(text);
        self.harness.step();
        self.key(Modifiers::NONE, Key::Enter);
    }

    fn tap(&mut self, pos: Pos2) {
        self.harness.event(Event::PointerMoved(pos));
        self.harness.step();
        for pressed in [true, false] {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            self.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        }
        self.harness.step();
    }
}

/// One made for tests, before the one of a person.
fn own(home: &Path) -> Vec<(&'static str, String)> {
    // Windows finds its folder for the data of programs in there, and Chrome starts for nobody who has none.
    fs::create_dir_all(home.join(if cfg!(windows) { "AppData/Local" } else { "" })).unwrap();
    let shell = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|folder| folder.join(format!("chrome-headless-shell{}", env::consts::EXE_SUFFIX)))
        .find(|program| program.is_file());
    shell.map(|program| ("BOITE_BROWSER", program.display().to_string())).into_iter().collect()
}

#[test]
fn a_person_opens_a_page_in_the_browser_of_the_agent() {
    let Some(core) = Core::among("browser", 0, own) else { return };
    core.conversation("Look at the bikes", "Here");
    let site = serve();
    let mut window = core.window();
    if !window.browses() {
        return;
    }
    window.enters("Enter an address", "file:///etc/hosts");
    window.see("Enter a web address");
    window.enters("Enter an address", &site);
    let tab = |window: &Harness<App>, name: &str| window.query_by_role_and_label(Role::Tab, name).is_some();
    window.until("its tab", |window| tab(window, "Bikes"));
    // Chrome draws the list of a page nowhere that is seen: the window does, and the arrows go through it.
    let page = |window: &Harness<App>| -> Option<Rect> {
        window.query_by_role_and_label(Role::Image, "Bikes").map(|page| page.rect())
    };
    window.until("the page", |window| page(window).is_some_and(|page| page.width() > 200.0));
    window.wait();
    // The limits are read once more a little after a turn.
    let rests = (0..3).any(|_| left_alone(&mut window, Duration::from_secs(5)) <= 1);
    assert!(rests, "a page that does not change asks for frames");
    let at = page(&window.harness).unwrap().min;
    window.tap(at + egui::vec2(20.0, 20.0));
    window.see("Options of the list");
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.key(Modifiers::NONE, Key::ArrowDown);
    window.key(Modifiers::NONE, Key::Enter);
    window.until("what was chosen", |window| tab(window, "Two bikes"));
    // An open list leaves the keyboard to who writes in the box, and chooses nothing then.
    window.tap(at + egui::vec2(20.0, 20.0));
    window.see("Options of the list");
    window.hit("the box", |window| window.query_by_role(Role::MultilineTextInput).map(|field| field.rect()));
    window.harness.event(Event::Text("Look at these".into()));
    window.harness.step();
    window.gone("Options of the list");
    assert_eq!(window.harness.get_by_role(Role::MultilineTextInput).value().as_deref(), Some("Look at these"));
    // By the pointer, a line of it is chosen still.
    window.tap(at + egui::vec2(20.0, 20.0));
    window.see("Options of the list");
    let line =
        |window: &Harness<App>| window.query_by_role_and_label(Role::ListBoxOption, "One bike").map(|line| line.rect());
    window.until("One bike", |window| line(window).is_some());
    let pos = line(&window.harness).unwrap().center();
    window.harness.event(Event::PointerMoved(pos));
    window.harness.step();
    // The hand of a person is there longer than a frame.
    for pressed in [true, false] {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        window.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        window.harness.run_steps(3);
    }
    window.until("what was chosen by the pointer", |window| tab(window, "One bike"));
    // The sign-ins of another profile: the page is read again without those of this one.
    window.click("Cookies: Default");
    let private =
        |window: &Harness<App>| window.query_by_role_and_label(Role::CheckBox, "Private").map(|choice| choice.rect());
    window.hit("Private", private);
    window.see("Cookies: Private");
    window.until("the page again", |window| tab(window, "Bikes"));
    window.click("New tab");
    window.enters("Enter an address", &format!("{site}/gone"));
    window.see("Page returned HTTP 404");
    window.click("Close Gone");
    window.until("one tab", |window| !tab(window, "Gone") && tab(window, "Bikes"));
    window.click("Close Bikes");
    window.see("Open a page in this conversation's browser");

    // What is too long to be copied whole is not cut.
    window.enters("Enter an address", &format!("{site}/long"));
    let shows =
        |window: &Harness<App>, name: &str| window.query_by_role_and_label(Role::Image, name).map(|page| page.rect());
    window.until("the long text", |window| shows(window, "Long").is_some_and(|page| page.width() > 200.0));
    window.wait();
    let at = shows(&window.harness, "Long").unwrap().min;
    window.tap(at + egui::vec2(60.0, 60.0));
    window.until("the keyboard in it", |window| shows(window, "Ready").is_some());
    // The copy does not overtake what comes before it.
    window.key(Modifiers::COMMAND, Key::A);
    window.harness.event(Event::Cut);
    window.harness.step();
    window.see("The selection was too long: its start was copied.");
    // The page is still, and what it said goes by itself.
    window.gone("The selection was too long: its start was copied.");
    assert!(tab(&window.harness, "Ready"), "the text was cut");

    // A page that comes while the person looks at something else.
    window.click("New tab");
    window.enters("Enter an address", &format!("{site}/slow"));
    window.wait();
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    window.see("This conversation has not changed any file yet");
    SLOW.store(false, Relaxed);
    // What the core answers once it came has a surface in front that did not ask.
    let start = Instant::now();
    while !CAME.load(Relaxed) {
        assert!(start.elapsed() < STUCK, "the page never came");
        window.wait();
    }
    window.wait();
    window.click("Browser");
    window.until("the page that came", |window| shows(window, "Slow").is_some());
}

#[test]
fn a_person_tests_a_page_and_keeps_a_video_of_it() {
    let Some(core) = Core::among("film", 0, own) else { return };
    core.conversation("Look at the bikes", "Here");
    let site = serve();
    let mut window = core.window();
    if !window.browses() {
        return;
    }
    let page = |window: &Harness<App>| -> Option<Rect> {
        window.query_by_role_and_label(Role::Image, "Ticks").map(|page| page.rect()).filter(|page| page.width() > 100.0)
    };
    window.enters("Enter an address", &format!("{site}/ticks"));
    window.until("the page", |window| page(window).is_some());
    let drawn = left_alone(&mut window, Duration::from_secs(3));
    assert!(
        (3..100).contains(&drawn),
        "a page that changes ten times a second had {drawn} frames in three, then {} in ten",
        left_alone(&mut window, Duration::from_secs(10))
    );

    // The video of a tab that closes is there too.
    let videos = || {
        let saved = fs::read_dir(env::home_dir().unwrap().join("Downloads")).into_iter().flatten().flatten();
        let names = saved.map(|file| file.file_name().display().to_string());
        names.filter(|name| name.starts_with("Ticks") && (name.ends_with(".mp4") || name.ends_with(".webm"))).count()
    };
    let before = videos();
    for (nth, ends) in ["Stop recording", "Close Ticks"].into_iter().enumerate() {
        window.click("Record this browser tab");
        window.until("a video that runs", |window| {
            window.query_by_role_and_label(Role::Button, "Stop recording").is_some()
        });
        window.wait();
        window.click(ends);
        window.see("Saved in");
        assert_eq!(videos(), before + nth + 1);
        window.click("Close");
        window.until("no more of it", |window| window.query_by_label_contains("Saved in").is_none());
    }

    window.enters("Enter an address", &format!("{site}/ticks"));
    window.until("the page again", |window| page(window).is_some());
    window.click("More options");
    window.press("Page diagnostics and actions");
    window.see("No bikes left");
    window.click("Clear the list");
    window.see("No page events captured.");
    window.click("Back to the page");
    window.click("Size and look of the page");
    window.take(Role::CheckBox, "iPhone SE · 375 × 667");
    let is_phone = |page: Rect| (page.width() / page.height() - 375.0 / 667.0).abs() < 0.01;
    window.until("the size of a phone", |window| page(window).is_some_and(is_phone));
    window.key(Modifiers::NONE, Key::Escape);

    // The page goes on, and nobody hears of it.
    let rests = |window: &mut Window, why: &str| {
        window.wait();
        assert!(left_alone(window, Duration::from_secs(3)) <= 1, "{why} asks for frames");
    };
    window.click("Pause");
    window.see("Paused");
    rests(&mut window, "a page that is paused");
    window.click("Resume");
    window.gone("Paused");
    window.until("the page once more", |window| page(window).is_some());
    let hides = |window: &mut Window, on: bool| {
        let root = window.harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default();
        root.minimized = Some(on);
        window.harness.step();
    };
    hides(&mut window, true);
    rests(&mut window, "a window nobody sees");
    hides(&mut window, false);
    window.until("pictures again", |window| page(window).is_some());
}

/// As in any other browser: a new tab, what is typed in a page, the mouse over it, a link that opens a tab and the bar.
#[test]
fn a_person_uses_a_page_by_hand() {
    let Some(core) = Core::among("hand", 0, own) else { return };
    core.conversation("Look at the bikes", "Here");
    let site = serve();
    let mut window = core.window();
    if !window.browses() {
        return;
    }
    let shows = |window: &Harness<App>, name: &str| {
        let page = window.query_by_role_and_label(Role::Image, name).map(|page| page.rect());
        page.filter(|page| page.width() > 200.0)
    };
    window.enters("Enter an address", &site);
    window.until("the first page", |window| shows(window, "Bikes").is_some());

    // The tab has its name by then, or the button moves away.
    window.wait();
    // A click that is over within a frame. What was written for the tab before is gone.
    let plus = window.harness.get_by_role_and_label(Role::Button, "New tab").rect().center();
    window.tap(plus);
    window.harness.step();
    let field = window.harness.get_by_role_and_label(Role::TextInput, "Enter an address");
    assert_eq!(field.value().unwrap_or_default(), "");
    window.harness.event(Event::Text(format!("{site}/hand")));
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the second page", |window| shows(window, "Hand").is_some());
    window.wait();
    let at = shows(&window.harness, "Hand").unwrap().min;

    // Each letter leaves before the core answered the one before.
    window.tap(at + egui::vec2(20.0, 20.0));
    for letter in "bonjour à tous!".chars() {
        window.harness.event(Event::Text(letter.into()));
        window.harness.step();
    }
    window.key(Modifiers::NONE, Key::ArrowLeft);
    window.key(Modifiers::NONE, Key::Delete);
    window.until("what was typed, in order", |window| shows(window, "bonjour à tous").is_some());

    // The page follows the mouse, with its button down or not. A hand never holds it still, and the address changed with
    // the last letter: the core takes nothing over the page until the picture that came after it.
    let (start, mut right) = (Instant::now(), false);
    while shows(&window.harness, "bonjour à tous over").is_none() {
        assert!(start.elapsed() < STUCK, "the mouse never came over the page: {:#?}", window.harness.root());
        window.harness.event(Event::PointerMoved(at + egui::vec2(if right { 100.0 } else { 99.0 }, 90.0)));
        right = !right;
        window.harness.step();
        let _ = window.woken.recv_timeout(Duration::from_millis(50));
    }
    let mut moves = |to: f32, button: Option<bool>, says: &str| {
        let pos = at + egui::vec2(to, 90.0);
        window.harness.event(Event::PointerMoved(pos));
        if let Some(pressed) = button {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            window.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        }
        window.harness.step();
        if !says.is_empty() {
            window.until(says, |window| shows(window, says).is_some());
        }
    };
    moves(100.0, Some(true), "");
    moves(200.0, None, "bonjour à tous over dragged");
    moves(200.0, Some(false), "bonjour à tous over dragged up");

    window.tap(at + egui::vec2(20.0, 130.0));
    window.until("the page of the link", |window| shows(window, "Gone").is_some());
    let bar = |window: &Harness<App>| {
        window.query_by_role_and_label(Role::TextInput, "Address of the page").map(|field| field.rect())
    };
    window.hit("the address", bar);
    window.harness.event(Event::Text(site.clone()));
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.until("the page of the address", |window| shows(window, "Bikes").is_some());
    assert_eq!(window.in_box().0, "", "it went to the agent");

    // A tab that a click opens does not come over the address of another one, which is being written by then.
    window.enters("Address of the page", &format!("{site}/hand"));
    window.until("the page with the link", |window| shows(window, "Hand").is_some());
    window.wait();
    let plus = window.harness.get_by_role_and_label(Role::Button, "New tab").rect().center();
    window.tap(at + egui::vec2(20.0, 130.0));
    window.tap(plus);
    window.harness.event(Event::Text("half".into()));
    window.harness.step();
    window.until("the tab of the link", |window| window.query_all_by_label_contains("Gone").next().is_some());
    window.harness.run_steps(3);
    let field = window.harness.get_by_role_and_label(Role::TextInput, "Enter an address");
    assert_eq!(field.value().unwrap_or_default(), "half");
}

/// The end of an answer has the panel ask again for all that it shows: what is on its way to the page still goes there.
#[test]
fn what_is_typed_in_a_page_while_answers_end_is_all_there() {
    let Some(core) = Core::among("hand-turns", 10, own) else { return };
    let thread = core.conversation("Look at the bikes", "Here");
    let site = serve();
    let mut window = core.window();
    if !window.browses() {
        return;
    }
    let page = |window: &Harness<App>, name: &str| {
        let page = window.query_by_role_and_label(Role::Image, name).map(|page| page.rect());
        page.filter(|page| page.width() > 200.0)
    };
    window.enters("Enter an address", &format!("{site}/hand"));
    window.until("the page", |window| page(window, "Hand").is_some());
    window.wait();
    let at = page(&window.harness, "Hand").unwrap().min;
    window.tap(at + egui::vec2(20.0, 20.0));
    let mut typed = String::new();
    for _ in 0..4 {
        core.does::<turns::Start>(json!({ "threadId": thread, "prompt": "More" }));
        let runs = |thread: &Thread| thread.status != ThreadStatus::Idle;
        while core.threads().iter().any(runs) {
            for letter in ["a", "b", "c"] {
                typed.push_str(letter);
                window.harness.event(Event::Text(letter.into()));
                window.harness.step();
            }
        }
    }
    // The name of a tab is the whole of it.
    window.until("all that was typed, in order", |window| window.query_all_by_label(&typed).next().is_some());
}

/// What goes from one machine to another waits until somebody wants it. On this computer nothing is in the way.
#[test]
fn a_page_of_another_machine_comes_when_a_person_shows_it() {
    let (Some(core), Some(other)) = (Core::paced("cover", 0), Core::among("cover-other", 0, own)) else { return };
    core.joins(&other);
    core.calls(&other, "Attic");
    other.conversation("Look at the bikes", "Here");
    let site = serve();
    let mut window = core.window();
    if !window.browses() {
        return;
    }
    window.enters("Enter an address", &site);
    let page = |window: &Harness<App>| window.query_by_role_and_label(Role::Image, "Bikes").is_some();
    window.until("the page", page);
    window.click("Stop watching and cover the view again");
    window.see("Nothing streams to this device until you show it.");
    window.wait();
    // The limits are read once more a little after a turn.
    let rests = (0..3).any(|_| left_alone(&mut window, Duration::from_secs(3)) <= 1);
    assert!(rests, "a page under its cover asks for frames");
    window.click("Show");
    window.until("the page once more", page);
}

/// A page that changes ten times a second, for as long as somebody looks at it.
#[test]
#[ignore = "a measure, not a check"]
fn speed_of_a_page_that_moves() {
    let Some(core) = Core::among("moves", 0, own) else { return };
    core.conversation("Look at the bikes", "Here");
    let site = serve();
    let mut window = core.window();
    if !window.browses() {
        return;
    }
    window.enters("Enter an address", &format!("{site}/ticks"));
    window.until("the page", |window| window.query_by_role_and_label(Role::Image, "Ticks").is_some());
    left_alone(&mut window, Duration::from_secs(20));
}
