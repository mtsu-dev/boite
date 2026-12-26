//! The icon beside the clock: it shows the window, or quits. Without one the window never hides.

use super::{Wish, opening::icon};
use crate::{
    texts::{SHOW, Text},
    words::Words,
};
use std::sync::Arc;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

const QUIT: Text = Text("Quit", "Quitter");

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

impl Tray {
    /// On the thread of the window. `tell` hears what a person does there.
    pub fn make(words: &'static Words, tell: impl Fn(Wish) + Clone + Send + Sync + 'static) -> Option<Self> {
        let (show, quit) = (MenuItem::new(words.say(SHOW), true, None), MenuItem::new(words.say(QUIT), true, None));
        let menu = Menu::with_items(&[&show, &quit]).ok()?;
        let drawn = icon();
        let icon = TrayIconBuilder::new()
            .with_id("boite")
            .with_icon(Icon::from_rgba(drawn.rgba, drawn.width, drawn.height).ok()?)
            .with_tooltip("Boite")
            .with_title(if cfg!(target_os = "linux") { "Boite" } else { "" })
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build()
            .ok()?;
        let (shows, quits, tells) = (show.id().clone(), quit.id().clone(), tell.clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if event.id == shows {
                tells(Wish::Show);
            } else if event.id == quits {
                tells(Wish::Quit);
            }
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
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
