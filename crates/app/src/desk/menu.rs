//! The menu bar of a Mac. The one it has without us names the program instead of Boite, quits without a word on Cmd+Q,
//! and copies nothing out of a page of the web.

use super::{
    brand,
    tray::{self, QUITS},
};
use crate::{
    desk::Wish,
    texts::{COPY, CUT, PASTE, Text, UNDO},
    words::Words,
};
use std::ptr;
use tray_icon::menu::{
    Menu, MenuItem, PredefinedMenuItem as Item, Result, Submenu,
    accelerator::{Accelerator, Code, Modifiers},
};

const ABOUT: Text = Text("About {}", "À propos de {}");
const HIDE: Text = Text("Hide {}", "Masquer {}");
const OTHERS: Text = Text("Hide Others", "Masquer les autres");
const ALL: Text = Text("Show All", "Tout afficher");
const QUIT: Text = Text("Quit {}", "Quitter {}");
const EDIT: Text = Text("Edit", "Édition");
const REDO: Text = Text("Redo", "Rétablir");
const SELECT: Text = Text("Select All", "Tout sélectionner");
const WINDOW: Text = Text("Window", "Fenêtre");
const MINIMIZE: Text = Text("Minimize", "Placer dans le Dock");
const ZOOM: Text = Text("Zoom", "Réduire/agrandir");
const FULL: Text = Text("Enter Full Screen", "Activer le mode plein écran");

pub struct Bar {
    _menu: Menu,
    words: &'static Words,
    /// Whether it has the menu that edits.
    edits: bool,
}

impl Bar {
    /// On the thread of the window, once it runs. `tell` hears that a person quits there.
    pub fn make(words: &'static Words, tell: impl Fn(Wish) + Send + Sync + 'static) -> Option<Self> {
        tray::hear(tell);
        Self::of(words, false)
    }

    fn of(words: &'static Words, edits: bool) -> Option<Self> {
        let menu = drawn(words, edits).ok()?;
        menu.init_for_nsapp();
        Some(Self { _menu: menu, words, edits })
    }

    /// Speaks as the window does, and edits while a page has the keyboard: such a page copies and pastes by this menu
    /// alone, and the window by its keys, which the menu would take from it.
    pub fn tend(&mut self, words: &'static Words, edits: bool) {
        if (self.edits != edits || !ptr::eq(self.words, words))
            && let Some(next) = Self::of(words, edits)
        {
            *self = next;
        }
    }
}

fn drawn(words: &Words, edits: bool) -> Result<Menu> {
    let name = brand::own().name;
    let say = |text| Some(words.say(text));
    // The window hears its key by itself and wants it held, unless a page has the keyboard: the page says nothing of it.
    let key = edits.then(|| Accelerator::new(Modifiers::META, Code::KeyQ));
    let quit = MenuItem::with_id(QUITS, words.fill(QUIT, name), true, key);
    let own = Submenu::with_items(
        name,
        true,
        &[
            &Item::about(Some(&words.fill(ABOUT, name)), None),
            &Item::separator(),
            &Item::services(None),
            &Item::separator(),
            &Item::hide(Some(&words.fill(HIDE, name))),
            &Item::hide_others(say(OTHERS)),
            &Item::show_all(say(ALL)),
            &Item::separator(),
            &quit,
        ],
    )?;
    let edit = Submenu::with_items(
        words.say(EDIT),
        true,
        &[
            &Item::undo(say(UNDO)),
            &Item::redo(say(REDO)),
            &Item::separator(),
            &Item::cut(say(CUT)),
            &Item::copy(say(COPY)),
            &Item::paste(say(PASTE)),
            &Item::select_all(say(SELECT)),
        ],
    )?;
    let window = Submenu::with_items(
        words.say(WINDOW),
        true,
        &[&Item::minimize(say(MINIMIZE)), &Item::maximize(say(ZOOM)), &Item::separator(), &Item::fullscreen(say(FULL))],
    )?;
    let menu = Menu::with_items(&[&own])?;
    if edits {
        menu.append(&edit)?;
    }
    menu.append(&window)?;
    Ok(menu)
}
