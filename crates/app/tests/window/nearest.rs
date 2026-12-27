//! Escape and Ctrl+S: each closes or saves what is nearest to the person, once, and nothing under it.

use super::{Core, Window, read::apart, written::text_of};
use egui::{Event, Key, Modifiers, Popup, accesskit::Role};
use egui_kittest::kittest::{By, Queryable};
use serde_json::json;
use std::fs;

impl Window<'_> {
    fn escapes(&mut self) {
        self.key(Modifiers::NONE, Key::Escape);
        self.harness.run_steps(2);
    }

    fn saves(&mut self) {
        self.key(Modifiers::COMMAND, Key::S);
        self.harness.run_steps(2);
    }

    /// The list is there, and the turn at work: neither key went further than what it was for.
    fn goes_on_under(&mut self, after: &str) {
        self.wait();
        for name in ["Stop", "Settings"] {
            assert!(self.harness.query_by_label(name).is_some(), "{name} is gone after {after}");
        }
    }

    fn shuts_the_search(&mut self) {
        self.key(Modifiers::COMMAND, Key::K);
        self.until("the search", |window| window.query_by_role(Role::TextInput).is_some());
        self.harness.run_steps(2);
        self.escapes();
        self.until("the end of the search", |window| window.query_by_role(Role::TextInput).is_none());
    }
}

#[test]
fn escape_and_save_are_for_what_is_nearest() {
    if !apart("nearest::escape_and_save_are_for_what_is_nearest") {
        return;
    }
    let Some(core) = Core::paced("nearest", 0) else { return };
    let site = core.folder.join("site");
    image::RgbImage::from_pixel(200, 60, image::Rgb([40, 90, 160])).save(site.join("shed.png")).unwrap();
    fs::write(site.join("list.txt"), "bread\n").unwrap();
    let id = core.conversation("At work", "/run boite attach shed.png\nHere it is.");
    core.rests(id);
    let mut window = core.window();
    window.click("At work");
    window.see("Here it is.");
    core.call::<api::turns::Start>(json!({ "threadId": id, "prompt": "/slow 60000\nThis takes an hour" }));
    window.see("Stop");

    // A picture covers all of it.
    window.hit("the picture", |window| {
        let all = window.query_all(By::new().role(Role::Button).label("shed.png"));
        all.map(|button| button.rect()).max_by(|one, other| one.area().total_cmp(&other.area()))
    });
    window.see("200 × 60");
    window.saves();
    window.see("Saved in Downloads");
    window.escapes();
    window.gone("Zoom in");
    window.goes_on_under("a picture");
    // A menu, the search, what asks over the window, and the words that are looked for.
    window.menu("At work");
    window.until("the menu", |window| Popup::is_any_open(&window.ctx));
    window.escapes();
    window.until("the end of the menu", |window| !Popup::is_any_open(&window.ctx));
    window.goes_on_under("a menu");
    window.shuts_the_search();
    window.goes_on_under("the search");
    window.harness.get_by_role(Role::MultilineTextInput).focus();
    window.harness.step();
    window.harness.event(Event::Paste(format!("Use sk-{} there", "sample".repeat(6))));
    window.see("API key detected");
    window.escapes();
    window.gone("API key detected");
    window.goes_on_under("a question over the window");
    window.key(Modifiers::COMMAND, Key::F);
    window.until("the words to find", |window| window.query_by_role(Role::TextInput).is_some());
    window.harness.run_steps(2);
    window.escapes();
    window.until("the end of it", |window| window.query_by_role(Role::TextInput).is_none());
    window.goes_on_under("the words to find");
    // A page goes back to the conversation.
    window.click("Settings");
    window.see("Appearance");
    window.escapes();
    window.see("Here it is.");
    window.goes_on_under("a page");

    // A file that is written in has both keys, and the box has them after it.
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    window.click("list.txt");
    window.writes("eggs\n");
    window.saves();
    window.until("the file on the disk", |_| fs::read_to_string(site.join("list.txt")).unwrap() == "eggs\nbread\n");
    window.goes_on_under("a file");
    window.escapes();
    assert_eq!(text_of(&window.harness).as_deref(), Some("eggs\nbread\n"));
    window.goes_on_under("the field of a file");
    window.saves();
    window.gone("Display options");
    window.saves();
    window.see("Display options");
    window.escapes();
    window.gone("Stop");
}

#[test]
fn escape_refuses_only_what_nothing_covers() {
    let Some(core) = Core::paced("refuses", 0) else { return };
    core.conversation("Asks first", "/allow rm -rf target");
    let mut window = core.window();
    window.click("Asks first");
    window.see("Allow once");
    window.shuts_the_search();
    window.menu("Asks first");
    window.escapes();
    window.wait();
    window.see("Allow once");
    window.escapes();
    window.gone("Allow once");
}
