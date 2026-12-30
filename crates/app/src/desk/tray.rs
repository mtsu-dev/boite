//! The icon beside the clock: it shows the window, or quits. Without one the window never hides.

use super::{Wish, brand, opening::icon};
use crate::{
    glance::Spot,
    texts::{SHOW, Text},
    words::Words,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

const QUIT: Text = Text("Quit", "Quitter");
/// What a click is known by: the menu bar of a Mac has the same `QUITS`.
const SHOWS: &str = "show";
pub const QUITS: &str = "quit";

pub struct Tray {
    _icon: TrayIcon,
    show: MenuItem,
    quit: MenuItem,
    /// What it speaks.
    words: &'static Words,
}

/// Whether this desktop shows such icons. On Linux it may ask the bus, and wait.
#[cfg(target_os = "linux")]
pub fn is_there() -> bool {
    let host = || {
        let bus = zbus::blocking::connection::Builder::session()?
            .method_timeout(std::time::Duration::from_millis(500))
            .build()?;
        let (name, path) = ("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher");
        zbus::blocking::Proxy::new(&bus, name, path, name)?.get_property::<bool>("IsStatusNotifierHostRegistered")
    };
    host().unwrap_or_default()
}

#[cfg(not(target_os = "linux"))]
pub const fn is_there() -> bool {
    true
}

fn spot(rect: &tray_icon::Rect) -> Spot {
    let (at, size) = (rect.position.cast::<i32>(), rect.size.cast::<i32>());
    [at.x, at.y, at.x + size.width, at.y + size.height]
}

/// Has what is chosen in a menu said there. The last one to ask is told.
pub fn hear(tell: impl Fn(Wish) + Send + Sync + 'static) {
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if event.id == SHOWS {
            tell(Wish::Show);
        } else if event.id == QUITS {
            tell(Wish::Quit);
        }
    })));
}

impl Tray {
    /// On the thread of the window. `tell` hears what a person does there.
    pub fn make(words: &'static Words, tell: impl Fn(Wish) + Clone + Send + Sync + 'static) -> Option<Self> {
        let show = MenuItem::with_id(SHOWS, words.say(SHOW), true, None);
        let quit = MenuItem::with_id(QUITS, words.say(QUIT), true, None);
        let menu = Menu::with_items(&[&show, &quit]).ok()?;
        let drawn = icon();
        let icon = TrayIconBuilder::new()
            .with_id("boite")
            .with_icon(Icon::from_rgba(drawn.rgba, drawn.width, drawn.height).ok()?)
            .with_tooltip(brand::own().name)
            .with_title(if cfg!(target_os = "linux") { brand::own().name } else { "" })
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build()
            .ok()?;
        hear(tell.clone());
        let over = AtomicBool::new(false);
        TrayIconEvent::set_event_handler(Some(move |event| {
            // The pointer that came there and left at once says nothing else on Windows, so what counts is that it moves.
            let hover = match &event {
                TrayIconEvent::Move { rect, .. } => Some(Some(spot(rect))),
                TrayIconEvent::Leave { .. } => Some(None),
                _ => None,
            };
            if let Some(hover) = hover.filter(|hover| over.swap(hover.is_some(), Relaxed) != hover.is_some()) {
                tell(Wish::Hover(hover));
            }
            let shows = match event {
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => true,
                // On Linux the desktop says what a click is.
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                    cfg!(target_os = "linux")
                }
                _ => false,
            };
            if shows {
                tell(Wish::Show);
            }
        }));
        Some(Self { _icon: icon, show, quit, words })
    }

    /// Speaks as the window does.
    pub fn speak(&mut self, words: &'static Words) {
        if self.words.say(SHOW) != words.say(SHOW) {
            self.show.set_text(words.say(SHOW));
            self.quit.set_text(words.say(QUIT));
            self.words = words;
        }
    }
}
