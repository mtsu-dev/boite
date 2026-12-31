//! The notifications of Windows. They need no shortcut in the Start menu, only the name of the program in the registry.

use super::Shows;
use crate::{
    app::{Seat, Shown},
    notices::{Errand, Heard, Hears, Notice},
};
use std::collections::HashMap;
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier},
    core::{HSTRING, IInspectable},
};

/// What Windows knows this program by.
const ID: &str = "com.boite.window";
/// How many are kept for a press on them. Windows itself shows no more of a program.
const MOST: usize = 20;

pub struct Service {
    desk: ToastNotifier,
    hears: Hears,
    /// The order in which they came, then what each is. A press on one that is dropped here opens nothing.
    order: Vec<String>,
    shown: HashMap<String, ToastNotification>,
}

impl Service {
    pub fn reach(hears: &Hears) -> Option<Self> {
        let known = format!(r"Software\Classes\AppUserModelId\{ID}");
        windows_registry::CURRENT_USER.create(known).and_then(|key| key.set_string("DisplayName", "Boite")).ok()?;
        let desk = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID)).ok()?;
        Some(Self { desk, hears: hears.clone(), order: Vec::new(), shown: HashMap::new() })
    }

    fn show(&mut self, notice: &Notice) -> windows::core::Result<()> {
        self.forget(&notice.id);
        let page = XmlDocument::new()?;
        page.LoadXml(&HSTRING::from(written(notice)))?;
        let toast = ToastNotification::CreateToastNotification(&page)?;
        let (hears, to): (Hears, (Seat, Shown)) = (self.hears.clone(), notice.to);
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            hears(Heard::Pressed(to));
            Ok(())
        }))?;
        self.desk.Show(&toast)?;
        self.order.push(notice.id.clone());
        self.shown.insert(notice.id.clone(), toast);
        if self.order.len() > MOST {
            let oldest = self.order.remove(0);
            self.shown.remove(&oldest);
        }
        Ok(())
    }

    /// Takes one away, if it is still there.
    fn forget(&mut self, name: &str) {
        self.order.retain(|known| known != name);
        self.shown.remove(name).into_iter().for_each(|toast| drop(self.desk.Hide(&toast)));
    }
}

impl Shows for Service {
    fn run(&mut self, errand: &Errand) -> Option<()> {
        match errand {
            Errand::Show(notice) => self.show(notice).ok(),
            Errand::Close(name) => {
                self.forget(name);
                Some(())
            }
            // Only what needs `unsafe` puts a number on the taskbar: the title of the window has it.
            Errand::Count(_) | Errand::Waits { .. } | Errand::Try => Some(()),
        }
    }
}

fn written(notice: &Notice) -> String {
    let plain = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (title, body) = (plain(&notice.title), plain(&notice.body));
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{body}</text></binding></visual></toast>"
    )
}
