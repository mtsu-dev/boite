//! A person on a page of their own browser, on the system whose pages come as pictures: they press, write, copy and
//! choose in it with the hands of the window. `tests/page.rs` has what a page does by itself.

use super::{Core, STUCK, Window};
use app::App;
use egui::{
    CursorIcon, Event, ImeEvent, Key, Modifiers, OutputCommand, PointerButton, Pos2, Rect, Vec2, accesskit::Role, vec2,
};
use egui_kittest::{Harness, kittest::Queryable};
use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

/// A field, a list and a link under one another, each as wide as the page. Its name is what was last said in them.
const BIKES: &str = "<!doctype html><title>Bikes</title><meta charset=utf-8>\
    <style>body{margin:0}body>*{display:block;box-sizing:border-box;width:100%;height:60px}</style>\
    <input onfocus='document.title=\"Writing\"' oninput='document.title=this.value'>\
    <select onchange='document.title=this.value'><option>None<option>One bike<option>Two bikes</select>\
    <a href=/other>The other one</a>";
const OTHER: &str = "<!doctype html><title>Other</title>";

fn serve() -> String {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = door.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for mut stream in door.incoming().flatten() {
            thread::spawn(move || {
                let mut asked = [0; 4096];
                let read = stream.read(&mut asked).unwrap_or_default();
                let page = if asked[..read].starts_with(b"GET /other") { OTHER } else { BIKES };
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close";
                let _ = write!(stream, "{head}\r\nContent-Length: {}\r\n\r\n{page}", page.len());
            });
        }
    });
    at
}

fn tab(window: &Harness<App>, name: &str) -> bool {
    window.query_by_role_and_label(Role::Button, &format!("Close {name}")).is_some()
}

impl Window<'_> {
    /// Where the page with this name stands, once it stays there.
    pub(super) fn stands(&mut self, name: &str) -> Rect {
        let place = |window: &Harness<App>| {
            let pages = window.query_all_by_role_and_label(Role::Button, name).map(|page| page.rect());
            pages.max_by(|one, other| one.area().total_cmp(&other.area()))
        };
        let start = Instant::now();
        loop {
            self.until(name, |window| place(window).is_some());
            let at = place(&self.harness);
            self.harness.step();
            if place(&self.harness) == at {
                return at.unwrap();
            }
            assert!(start.elapsed() < STUCK, "{name} never stays at its place");
        }
    }

    /// Presses so far from the top right corner of a page, once it says that it has something to press there. What is
    /// above it may still move it.
    pub(super) fn finds_button(&mut self, page: &str, from: Vec2) {
        let start = Instant::now();
        loop {
            let at = self.stands(page).right_top() + from;
            self.harness.event(Event::PointerMoved(at));
            self.harness.step();
            let is_there = self.harness.output().platform_output.cursor_icon == CursorIcon::PointingHand;
            if is_there && self.stands(page).right_top() + from == at {
                return self.pokes(at, PointerButton::Primary);
            }
            assert!(start.elapsed() < STUCK, "nothing to press at {at}");
            let _ = self.woken.recv_timeout(Duration::from_millis(50));
        }
    }

    fn pokes(&mut self, at: Pos2, button: PointerButton) {
        self.harness.event(Event::PointerMoved(at));
        self.harness.step();
        for pressed in [true, false] {
            self.harness.event(Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE });
            self.harness.step();
        }
    }

    /// A key that writes this, as the system tells it: both at once.
    fn strikes(&mut self, key: Key, text: &str) {
        let event =
            |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE };
        self.harness.input_mut().events.extend([event(true), Event::Text(text.into()), event(false)]);
        self.harness.step();
    }
}

#[test]
fn a_person_writes_copies_and_chooses_in_a_page() {
    if !cfg!(target_os = "linux") || !app::web::draws() {
        println!("skipped: no page comes as pictures here");
        return;
    }
    let Some(core) = Core::paced("surfs", 0) else { return };
    let thread = core.conversation("Look at the bikes", "Here");
    core.rests(thread);
    let mut window = core.window();
    window.click("Look at the bikes");
    window.click("Panel");
    window.press("Files");
    window.see("Close Files");
    window.finds("your sign-ins");
    window.enters("Search or enter URL", &format!("http://{}", serve()));
    window.until("the page", |window| tab(window, "Bikes"));
    let corner = window.stands("Bikes").min + vec2(40.0, 0.0);
    let [field, list, link] = [30.0, 90.0, 128.0].map(|down| corner + vec2(0.0, down));

    window.pokes(field, PointerButton::Primary);
    window.until("the field that takes the keys", |window| tab(window, "Writing"));
    // A key of a French keyboard, a dead one, and what an input method writes.
    window.strikes(Key::Num2, "é");
    window.strikes(Key::E, "ê");
    window.until("what the keys wrote", |window| tab(window, "éê"));
    window.harness.event(Event::Ime(ImeEvent::Commit("œŵ".into())));
    window.harness.step();
    window.until("what was written", |window| tab(window, "éêœŵ"));
    window.key(Modifiers::CTRL, Key::A);
    window.harness.event(Event::Copy);
    window.harness.step();
    let copied = |command: &OutputCommand| matches!(command, OutputCommand::CopyText(text) if text == "éêœŵ");
    window.until("what was copied", |window| window.output().platform_output.commands.iter().any(copied));
    window.harness.event(Event::Paste("Red bike".into()));
    window.until("what was pasted", |window| tab(window, "Red bike"));

    window.pokes(list, PointerButton::Primary);
    window.take(Role::CheckBox, "Two bikes");
    window.until("what was chosen", |window| tab(window, "Two bikes"));

    window.pokes(link, PointerButton::Secondary);
    window.click("Open link in new tab");
    window.until("the other page", |window| tab(window, "Other"));
    // The keys are ours again beside the page.
    window.enters("Search or enter URL", "file:///etc/hosts");
    window.see("Enter a valid HTTP or HTTPS address");
}
