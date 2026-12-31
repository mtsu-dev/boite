//! What a person does with one conversation or one project of the list, from its row to the pages of what left it.

use super::{Core, Window};
use api::{ThreadId, Time, mochis, projects, threads, trash};
use app::App;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
};

impl Core {
    pub(super) fn titled(&self, title: &str) -> threads::Thread {
        let params = threads::ListParams { include_archived: true, ..Default::default() };
        let all = self.call::<threads::List>(serde_json::to_value(params).unwrap()).read().unwrap();
        all.into_iter().find(|thread| thread.title == title).unwrap()
    }

    pub(super) fn project(&self, name: &str) -> projects::Project {
        self.call::<projects::List>(json!({})).into_iter().find(|project| project.name == name).unwrap()
    }
}

impl Window<'_> {
    /// Lets the window live until the core has it so.
    pub(super) fn holds(&mut self, what: &str, done: impl Fn() -> bool) {
        for _ in 0..20 {
            if done() {
                return;
            }
            self.wait();
        }
        panic!("the core never had {what}, in {:#?}", self.harness.root());
    }

    pub(super) fn middle(&self, name: &str) -> Pos2 {
        self.harness.get_by_role_and_label(Role::Button, name).rect().center()
    }

    /// Takes one of them over another, and lets it go there.
    pub(super) fn drag(&mut self, from: Pos2, to: Pos2) {
        let button = |pos, pressed| {
            let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
            Event::PointerButton { pos, button, pressed, modifiers }
        };
        let way = (0..=8).map(|step| Event::PointerMoved(from.lerp(to, step as f32 / 8.0)));
        let events = [Event::PointerMoved(from), button(from, true)].into_iter().chain(way);
        for event in events.chain([Event::PointerMoved(to), button(to, false)]) {
            self.harness.event(event);
            self.harness.step();
        }
    }
}

#[test]
fn a_conversation_goes_and_comes_back_from_its_menu() {
    let Some(core) = Core::paced("row-menu", 0) else { return };
    core.quiet("Garden", 2);
    core.mochi("Fern", None);
    let mut window = core.window();
    window.see("Garden 1");
    // A moment of its own, in the words that the window writes it with.
    window.menu("Garden 0");
    window.click("Hide until later");
    window.click("Pick a date and time");
    window.see("Hide until");
    window.fits(&["Hide", "Cancel"]);
    window.key(Modifiers::NONE, Key::Enter);
    window.holds("it put off", || core.titled("Garden 0").snoozed_until.is_some_and(|until| until.0 > Time::now().0));
    window.click("Hidden until later · 1");
    window.menu("Garden 0");
    window.click("Show now");
    window.holds("it back", || core.titled("Garden 0").snoozed_until.is_none());
    // Its address has its machine and its id. What reads the clipboard is among the tests of the network, for Unix alone.
    let id = core.titled("Garden 0").id;
    #[cfg(unix)]
    {
        window.menu("Garden 0");
        let link = window.copies("Copy conversation link");
        assert!(link.ends_with(&format!("/{id}")) && !link.starts_with('/'), "{link}");
        window.gone("Copied");
    }
    // A mochi takes it.
    window.menu("Garden 0");
    window.click("Give to a mochi");
    window.press("Fern");
    let given = |id: ThreadId| {
        let known: mochis::Snapshot = core.call::<mochis::Get>(json!({}));
        serde_json::to_string(&known).unwrap().contains(&id.to_string())
    };
    window.holds("the mochi that has it", || given(id));
}

#[test]
fn a_row_has_its_own_ways_under_shift_and_another_name_with_f2() {
    let Some(core) = Core::paced("row-ways", 0) else { return };
    core.quiet("Garden", 2);
    let mut window = core.window();
    window.see("Garden 1");
    window.hover("Garden 0");
    window.harness.event(Event::ModifiersChanged(Modifiers::SHIFT));
    window.harness.step();
    window.see("Copy conversation link");
    window.harness.event(Event::ModifiersChanged(Modifiers::NONE));
    window.harness.step();
    window.gone("Copy conversation link");

    window.harness.get_by_role_and_label(Role::Button, "Garden 0").focus();
    window.harness.step();
    window.key(Modifiers::NONE, Key::F2);
    window.until("its name", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.step();
    window.key(Modifiers::COMMAND, Key::A);
    window.harness.get_by_role(Role::TextInput).type_text("Tomatoes");
    window.harness.step();
    window.key(Modifiers::NONE, Key::Enter);
    window.see("Tomatoes");
    window.holds("its name", || core.threads().iter().any(|thread| thread.title == "Tomatoes"));
}

#[test]
fn the_keyboard_goes_past_a_row_with_a_crew() {
    let Some(core) = Core::paced("row-tab", 0) else { return };
    core.quiet("Garden", 1);
    core.conversation("Count the bikes", "/run boite delegate spawn /ask now? --title Station\nI wait for it");
    let mut window = core.window();
    window.see("Garden 0");
    window.see("Count the bikes");
    window.see("1 subagent");
    window.wait();
    window.harness.get_by_role_and_label(Role::Button, "Count the bikes").focus();
    window.harness.step();
    // The buttons of the row, its crew, then what is under it: never the row again.
    for nth in 0..8 {
        window.key(Modifiers::NONE, Key::Tab);
        window.harness.step();
        let again = window.harness.get_by_role_and_label(Role::Button, "Count the bikes").is_focused();
        assert!(!again, "Tab is back on the row after {nth} more");
    }
}

#[test]
fn a_project_and_a_conversation_go_where_they_are_dropped() {
    let Some(core) = Core::paced("row-drag", 0) else { return };
    core.quiet("Garden", 1);
    core.quiet("Kitchen", 1);
    let mut window = core.window();
    window.see("Kitchen 0");
    // Nothing moves under the pointer any more.
    window.wait();
    let (from, to) = (window.middle("Garden 0"), window.middle("Kitchen 0"));
    window.drag(from, to);
    let kitchen = core.project("Kitchen").id;
    window.holds("it in the other project", || core.titled("Garden 0").project_id == Some(kitchen));
    // Projects are dragged in the order of the person alone.
    window.click("Display options");
    window.tick("Custom order");
    window.key(Modifiers::NONE, Key::Escape);
    // One of them is empty now, and would be at the foot.
    window.click("Display options");
    window.tick("Inactive projects");
    window.key(Modifiers::NONE, Key::Escape);
    window.wait();
    let above = |window: &Window| window.middle("Garden").y < window.middle("Kitchen").y;
    let was = above(&window);
    let [first, last] = if was { ["Garden", "Kitchen"] } else { ["Kitchen", "Garden"] };
    let (from, to) = (window.middle(first), window.middle(last));
    window.drag(from, to + vec2(0.0, 15.0));
    window.wait();
    assert_ne!(above(&window), was, "{first} is under {last}");
}

#[test]
fn the_list_shows_one_project_and_is_as_wide_as_a_person_pulls_it() {
    let Some(core) = Core::paced("row-one", 0) else { return };
    core.quiet("Garden", 1);
    core.quiet("Kitchen", 1);
    core.conversation("Clean the cache", "/allow rm -rf target/tmp");
    let mut window = core.window();
    window.see("Kitchen 0");
    window.see("Activity, 1");
    window.click("Display options");
    window.tick("Recent");
    window.click("All projects");
    window.tick("Kitchen");
    window.key(Modifiers::NONE, Key::Escape);
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Garden 0");
    window.see("Kitchen 0");
    // What waits elsewhere is hidden here, and still told.
    window.gone("Clean the cache");
    window.see("Activity, 1");
    let edge = |window: &Window| {
        window
            .harness
            .get_by_role_and_label(Role::Splitter, "Resize the sidebar, double-click to reset")
            .rect()
            .center()
    };
    let from = edge(&window);
    window.drag(from, from + vec2(60.0, 0.0));
    let now = edge(&window);
    assert!((now.x - from.x - 60.0).abs() < 2.0, "{from} then {now}");
    // What hides the others is said above the list, and is a press away from gone.
    window.click("Remove the Kitchen filter");
    window.see("Garden 0");
    window.gone("Remove the Kitchen filter");
}

#[test]
fn the_title_bar_leads_to_the_list_and_to_the_checks() {
    let Some(core) = Core::paced("row-head", 0) else { return };
    core.quiet("Garden", 2);
    let mut window = core.window();
    window.click("Garden 0");
    window.click("Toggle the sidebar");
    window.gone("Garden 1");
    window.click("Back to the Garden conversations");
    window.see("Garden 1");
    let focused = |window: &Harness<App>| {
        window.query_all_by_role_and_label(Role::Button, "Garden 0").any(|row| row.accesskit_node().is_focused())
    };
    window.until("its row with the keyboard", focused);
}

/// Answers whoever asks with this, on an address of its own.
fn served(body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(format!("{head}{body}").as_bytes());
        }
    });
    format!("http://{address}/news.json")
}

#[test]
fn news_of_boite_is_read_once() {
    let item = |id: &str, title: &str| {
        let words = json!({ "title": title, "body": "The first line.\nAnd the rest of it." });
        json!({ "id": id, "at": "2026-01-01", "url": "https://news.example/", "text": { "en": words } })
    };
    let file = json!({ "version": 1, "items": [item("one", "Doors open"), item("two", "A window too")] });
    let put = |_: &std::path::Path| vec![("BOITE_ANNOUNCEMENTS_URL", served(file.to_string()))];
    let Some(core) = Core::among("row-news", 0, put) else { return };
    core.quiet("Garden", 1);
    let mut window = core.window();
    window.press("2 unread");
    window.see("News from Boite");
    window.click("Doors open");
    window.see("Read more");
    window.click("Dismiss: Doors open");
    window.gone("Doors open");
    window.see("1 unread");
    window.click("Mark news as read");
    window.gone("A window too");
    window.gone("News from Boite");
}

#[test]
fn what_was_archived_or_deleted_comes_back_from_the_settings() {
    let Some(core) = Core::paced("row-archive", 0) else { return };
    core.quiet("Garden", 4);
    for (title, done) in [("Garden 0", true), ("Garden 1", false)] {
        core.call::<threads::Archive>(json!({ "threadId": core.titled(title).id, "onlyIfIdle": done }));
    }
    core.call::<threads::Remove>(json!({ "threadId": core.titled("Garden 2").id }));
    let mut window = core.window();
    window.see("Garden 3");
    window.click("Settings");
    // Found by its words in any order, whatever their accents.
    let field = |window: &Harness<App>| window.query_by_role_and_label(Role::TextInput, "Search settings").is_some();
    window.until("the search", field);
    window.harness.get_by_role_and_label(Role::TextInput, "Search settings").focus();
    window.harness.get_by_role_and_label(Role::TextInput, "Search settings").type_text("CONVERSÁTIONS archived");
    window.harness.step();
    // It is in the list of the pages and in what is found on them.
    let page = |window: &Harness<App>| {
        window.query_all_by_role_and_label(Role::Button, "Archived conversations").next().map(|one| one.rect())
    };
    window.hit("Archived conversations", page);
    window.until("both", |window| window.query_by_role_and_label(Role::Tab, "Archived · 2").is_some());
    let says = |title: &'static str, said: &'static str| {
        move |window: &Harness<App>| {
            let row = window.query_by_role_and_label(Role::Button, title);
            row.and_then(|row| row.accesskit_node().description()).is_some_and(|about| about.contains(said))
        }
    };
    window.until("why one is there", says("Garden 0", "Marked done"));
    window.until("when it goes", says("Garden 0", "Deleted on "));
    window.until("why the other is", says("Garden 1", "Archived by you"));
    // The first one is the last that was archived.
    let first = |window: &Harness<App>| {
        window.query_all_by_role_and_label(Role::Button, "Restore").next().map(|one| one.rect())
    };
    window.hit("Restore", first);
    window.see("Open");
    window.holds("it back", || !core.titled("Garden 1").archived || !core.titled("Garden 0").archived);

    window.part("Deleted · 1");
    window.see("Permanent deletion: ");
    window.click("Restore");
    window.see("No deleted conversation to restore on this machine.");
    assert!(core.call::<trash::Deleted>(json!({})).read().unwrap().is_empty());
    assert!(core.threads().iter().any(|thread| thread.title == "Garden 2"));
}

#[test]
fn the_foot_counts_a_mochi_at_work() {
    let Some(core) = Core::paced("row-mochi", 0) else { return };
    core.mochi("Olive", None);
    let mut window = core.window();
    window.press("Olive, Done");
    window.see("Copy");
    window.write("/slow 60000\nThis takes an hour");
    window.see("1 conversation or mochi at work");
}
