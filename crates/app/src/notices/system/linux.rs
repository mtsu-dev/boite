//! The notification service of a Linux desktop, over D-Bus.

use super::Shows;
use crate::{
    app::{Seat, Shown},
    notices::{Errand, Heard, Hears, Notice},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    thread,
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::Value,
};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// What a dock calls this program.
const APP: &str = "application://boite.desktop";
const DOCK: (&str, &str) = ("/com/canonical/unity/launcherentry/boite", "com.canonical.Unity.LauncherEntry");
/// What the service calls a press on the notification itself.
const PRESS: &str = "default";

/// The number of each notice there, by its name, and where a press on it leads.
type Notices = Arc<Mutex<HashMap<u32, (String, (Seat, Shown))>>>;

pub struct Service {
    connection: Connection,
    desk: Proxy<'static>,
    /// The words can hold tags, so those of an agent are written without any.
    marks: bool,
    shown: Notices,
}

impl Service {
    pub fn reach(hears: &Hears) -> Option<Self> {
        let connection = Connection::session().ok()?;
        let desk = Proxy::new(&connection, NAME, PATH, NAME).ok()?;
        let can: Vec<String> = desk.call("GetCapabilities", &()).ok()?;
        let shown = Notices::default();
        let (known, hears) = (shown.clone(), hears.clone());
        let mut signals = desk.receive_all_signals().ok()?;
        let listen = move || {
            for signal in signals.by_ref() {
                let header = signal.header();
                let Some(member) = header.member() else { continue };
                let Ok(mut known) = known.lock() else { return };
                match member.as_str() {
                    "ActionInvoked" => {
                        let pressed = signal.body().deserialize::<(u32, String)>().ok();
                        let to = pressed.and_then(|(number, _)| known.get(&number).map(|(_, to)| *to));
                        to.into_iter().for_each(|to| hears(Heard::Pressed(to)));
                    }
                    "NotificationClosed" => {
                        let closed = signal.body().deserialize::<(u32, u32)>().ok();
                        closed.and_then(|(number, _)| known.remove(&number));
                    }
                    _ => {}
                }
            }
        };
        thread::Builder::new().name("presses".into()).spawn(listen).ok()?;
        Some(Self { connection, desk, marks: can.iter().any(|one| one == "body-markup"), shown })
    }

    fn show(&self, notice: &Notice) -> Option<()> {
        let body = if self.marks { plain(&notice.body) } else { notice.body.clone() };
        let presses = [PRESS, &notice.press];
        let hints = HashMap::from([("desktop-entry", Value::from("boite"))]);
        let before = self.number(&notice.id).unwrap_or_default();
        // The service says for how long.
        let asked = ("Boite", before, "boite", &*notice.title, &*body, &presses[..], hints, -1i32);
        // A press is heard after this: its number is known first.
        let mut shown = self.shown.lock().ok()?;
        let number: u32 = self.desk.call("Notify", &asked).ok()?;
        shown.insert(number, (notice.id.clone(), notice.to));
        Some(())
    }

    fn number(&self, name: &str) -> Option<u32> {
        let shown = self.shown.lock().ok()?;
        shown.iter().find(|(_, (known, _))| known == name).map(|(number, _)| *number)
    }
}

impl Shows for Service {
    fn run(&mut self, errand: &Errand) -> Option<()> {
        match errand {
            Errand::Show(notice) => self.show(notice),
            Errand::Close(name) => match self.number(name) {
                Some(number) => self.desk.call("CloseNotification", &(number,)).ok(),
                None => Some(()),
            },
            Errand::Count(count) => {
                let shows = [("count", Value::from(*count as i64)), ("count-visible", Value::from(*count > 0))];
                let shows = HashMap::from(shows);
                self.connection.emit_signal(None::<&str>, DOCK.0, DOCK.1, "Update", &(APP, shows)).ok()
            }
            Errand::Waits { .. } | Errand::Try => Some(()),
        }
    }
}

fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
