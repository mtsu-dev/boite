//! A person in the browser of a conversation, with a real Chrome that has no window, on pages this test serves.

use super::{Core, Window, speed::left_alone};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, accesskit::Role};
use egui_kittest::{
    Harness,
    kittest::Queryable,
};
use std::{
    env, fs,
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

/// A list at the top left, which names the page by what is chosen in it.
const BIKES: &str = "<!doctype html><title>Bikes</title><style>body{margin:0}select{width:300px;height:60px}</style>\
    <select onchange='document.title=this.value'><option>None<option>One bike<option>Two bikes</select>\
    <p>Eleven at the station";

/// Serves the pages for as long as the test lives. Says where.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut asked = [0; 4096];
            let read = stream.read(&mut asked).unwrap_or_default();
            let gone = asked[..read].starts_with(b"GET /gone");
            let (code, page) = if gone { ("404 Not Found", "<title>Gone</title>") } else { ("200 OK", BIKES) };
            let head = format!("HTTP/1.1 {code}\r\nContent-Type: text/html\r\nConnection: close\r\n");
            let _ = write!(stream, "{head}Content-Length: {}\r\n\r\n{page}", page.len());
        }
    });
    address
}

impl Window<'_> {
    /// Writes in the field that has this name, and presses Enter.
    fn enters(&mut self, name: &str, text: &str) {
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

#[test]
fn a_person_opens_a_page_in_the_browser_of_the_agent() {
    // One made for tests, before the one of a person.
    let own = |home: &std::path::Path| {
        // Windows finds its folder for the data of programs in there, and Chrome starts for nobody who has none.
        fs::create_dir_all(home.join(if cfg!(windows) { "AppData/Local" } else { "" })).unwrap();
        let shell = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .map(|folder| folder.join(format!("chrome-headless-shell{}", env::consts::EXE_SUFFIX)))
            .find(|program| program.is_file());
        shell.map(|program| ("BOITE_BROWSER", program.display().to_string())).into_iter().collect()
    };
    let Some(core) = Core::among("browser", 0, own) else { return };
    core.conversation("Look at the bikes", "Here");
    let site = serve();
    let mut window = core.window();
    window.click("Look at the bikes");
    window.see("Worked for");
    window.click("Panel");
    window.key(Modifiers::NONE, Key::B);
    let (page, none) = ("Open a page in this conversation's browser", "No agent browser on");
    let says = |window: &Harness<App>, text| window.query_all_by_label_contains(text).next().is_some();
    window.until("a browser or none", |window| says(window, page) || says(window, none));
    if says(&window.harness, none) {
        return println!("skipped: no Chrome on this machine");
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
    assert!(left_alone(&mut window, Duration::from_secs(5)) <= 1, "a page that does not change asks for frames");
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
    let line = |window: &Harness<App>| {
        window.query_by_role_and_label(Role::ListBoxOption, "One bike").map(|line| line.rect())
    };
    window.hit("One bike", line);
    window.until("what was chosen by the pointer", |window| tab(window, "One bike"));
    // The sign-ins of another profile: the page is read again without those of this one.
    window.click("Cookies: Default");
    let private = |window: &Harness<App>| {
        window.query_by_role_and_label(Role::CheckBox, "Private").map(|choice| choice.rect())
    };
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
}
