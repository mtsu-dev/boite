//! What a page copies goes to the window, which is in front and stays there: some desktops hear nobody else. What is to
//! be pasted comes from it the same way.

use crate::say;
use gtk::{
    Clipboard,
    gdk::{Display, SELECTION_CLIPBOARD, selection_owner_get},
    glib::{prelude::*, timeout_add_local_once},
};
use page::Said;
use std::{cell::RefCell, rc::Rc, time::Duration};

/// How long after a key or a press a page has copied something, if it does. A slow one is heard later.
const SOON: [Duration; 2] = [Duration::from_millis(60), Duration::from_millis(500)];

pub struct Copies {
    page: u32,
    /// What the window lent for a paste.
    lent: Rc<RefCell<Option<String>>>,
}

impl Copies {
    pub fn new(page: u32) -> Self {
        Self { page, lent: Rc::default() }
    }

    /// Looks whether what was just done copied something.
    pub fn look(&self) {
        for soon in SOON {
            let (page, lent) = (self.page, self.lent.clone());
            timeout_add_local_once(soon, move || copied(page, &lent));
        }
    }

    /// Puts this where the page looks for what to paste. On X11 it finds that by itself, pictures too.
    pub fn lends(&self, text: &str) {
        let clipboard = Clipboard::get(&SELECTION_CLIPBOARD);
        let is_x11 = Display::default().is_some_and(|display| display.type_().name() == "GdkX11Display");
        if !is_x11 || clipboard.wait_for_targets().is_none_or(|all| all.is_empty()) {
            self.lent.replace(Some(text.into()));
            clipboard.set_text(text);
        }
    }
}

/// Says what this program has copied, and no longer has it.
fn copied(page: u32, lent: &RefCell<Option<String>>) {
    // That of another program has no window here.
    if selection_owner_get(&SELECTION_CLIPBOARD).is_none() {
        return;
    }
    let clipboard = Clipboard::get(&SELECTION_CLIPBOARD);
    let Some(text) = clipboard.wait_for_text().map(String::from).filter(|text| !text.is_empty()) else { return };
    if lent.borrow().as_ref() != Some(&text) {
        clipboard.clear();
        say(page, &Said::Copied(text));
    }
}
