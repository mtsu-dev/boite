//! A person in their own browser. No page is drawn in a window that is only tested, but on Linux: what stands around one
//! is, and what is kept of it. `tests/page.rs` opens real ones, and `surfs.rs` writes in one.

use super::{Core, Window, settings::write};
use app::App;
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::{Value, json};
use std::fs;

const ADDRESS: &str = "Search or enter URL";
const NOT_ONE: &str = "Enter a valid HTTP or HTTPS address, or a search query.";

fn address(window: &Harness<App>) -> Option<String> {
    window.query_by_role_and_label(Role::TextInput, ADDRESS)?.value()
}

/// Whether it is in front, where it can be closed.
fn tab(window: &Harness<App>, name: &str) -> bool {
    window.query_by_role_and_label(Role::Button, &format!("Close {name}")).is_some()
}

impl Window<'_> {
    fn stands_at(&mut self, url: &str) {
        self.until(url, |window| address(window).as_deref() == Some(url));
    }
}

#[test]
fn a_person_goes_through_the_tabs_of_their_own_browser() {
    let Some(core) = Core::paced("own-browser", 0) else { return };
    let thread = core.conversation("Look at the bikes", "Here");
    core.rests(thread);
    let kept = core.folder.join("data/window.json");
    let read = || serde_json::from_slice::<Value>(&fs::read(&kept).unwrap()).unwrap();
    let mut left = read();
    let page = "default/0199a000-0000-7000-8000-000000000001";
    left["panel"] = json!({
        "of": [[thread, { "open": true, "surfaces": [{ "site": page }], "at": 0 }]],
        "sites": [{ "id": page, "url": "https://bikes.example/map", "title": "Eleven bikes" }],
    });
    write(&kept, &left);

    let mut window = core.window();
    window.click("Look at the bikes");
    window.until("its tab", |window| tab(window, "Eleven bikes"));
    window.stands_at("https://bikes.example/map");
    // Only on Linux do the pages want no window to stand in.
    if !(cfg!(target_os = "linux") && app::web::draws()) {
        window.see("The page could not be opened.");
    }
    window.enters(ADDRESS, "file:///etc/hosts");
    window.see(NOT_ONE);
    assert_eq!(address(&window.harness).as_deref(), Some("file:///etc/hosts"), "what was written is lost");
    // Escape gives the address of the page back.
    window.key(Modifiers::NONE, Key::Escape);
    window.stands_at("https://bikes.example/map");
    window.gone(NOT_ONE);
    window.enters(ADDRESS, "chains.example/oil");
    window.stands_at("https://chains.example/oil");

    window.click("Browser profile: Default");
    window.take(Role::CheckBox, "New private tab");
    window.until("a tab of its own", |window| tab(window, "Untitled page"));
    window.enters(ADDRESS, "secret.example/gift");
    window.stands_at("https://secret.example/gift");
    window.see("Browser profile: Private");
    drop(window);
    let (now, written) = (read(), fs::read_to_string(&kept).unwrap());
    assert_eq!(now["panel"]["sites"][0]["url"], "https://chains.example/oil");
    assert!(!written.contains("secret.example"), "where a private tab went is written down");

    // It is still private, and nowhere, in a window that begins.
    let mut window = core.window();
    window.see("Browser profile: Private");
    window.stands_at("");
    window.key(Modifiers::COMMAND, Key::W);
    window.stands_at("https://chains.example/oil");
}
