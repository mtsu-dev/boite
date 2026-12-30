//! The icon beside the clock, on a bus of its own where a small host stands in for the desktop, and the start at the
//! sign-in of a person whose home is a folder of the test.

use super::{Folder, STUCK, program, until};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc::{Sender, channel},
};
use zbus::{
    blocking::{Connection, Proxy, connection::Builder},
    message::Header,
};

pub struct Bus(Child, pub String);

impl Bus {
    pub fn open() -> Option<Self> {
        let mut daemon = Command::new("dbus-daemon");
        daemon.args(["--session", "--print-address", "--nofork"]).stdout(Stdio::piped()).stderr(Stdio::null());
        let Ok(mut daemon) = daemon.spawn() else {
            eprintln!("skipped: dbus-daemon is not installed here");
            return None;
        };
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        Some(Self(daemon, address.trim().into()))
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

/// What a desktop with icons beside its clock answers. It gives the name on the bus of each one.
pub struct Host(pub Sender<String>);

impl Host {
    pub fn on(self, bus: &Bus) -> Connection {
        let host = Builder::address(&*bus.1).unwrap().name("org.kde.StatusNotifierWatcher").unwrap();
        host.serve_at("/StatusNotifierWatcher", self).unwrap().build().unwrap()
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Host {
    fn register_status_notifier_item(&self, _service: String, #[zbus(header)] header: Header<'_>) {
        self.0.send(header.sender().unwrap().to_string()).unwrap();
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
}

#[test]
fn closing_hides_the_window_only_while_an_icon_brings_it_back() {
    let Some(bus) = program().and(Bus::open()) else { return };
    let (tell, registered) = channel();
    let host = Host(tell).on(&bus);
    let folder = Folder::new("tray");
    std::fs::create_dir(folder.data()).unwrap();
    // As a person chose it in the desktop app that came before.
    std::fs::write(folder.data().join("shell-settings.json"), r#"{"close_to_tray":true}"#).unwrap();
    let start = folder.start_with("tray", &[("DBUS_SESSION_BUS_ADDRESS", &*bus.1)]);
    assert_eq!(start.next(), "window");
    let name = registered.recv_timeout(STUCK).expect("no icon came");
    assert_eq!(start.next(), "hides");
    let person = Builder::address(&*bus.1).unwrap().build().unwrap();
    let icon = Proxy::new(&person, name, "/StatusNotifierItem", "org.kde.StatusNotifierItem").unwrap();
    assert_eq!(icon.get_property::<String>("Title").unwrap(), "Boite");
    icon.call_method("Activate", &(0i32, 0i32)).unwrap();
    assert_eq!(start.next(), "shows");
    // The desktop takes its icons away.
    drop((host, icon));
    until("the bus forgets the host", || {
        let bus = Proxy::new(&person, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus").unwrap();
        !bus.call::<_, _, bool>("NameHasOwner", &"org.kde.StatusNotifierWatcher").unwrap()
    });
    start.go();
    assert_eq!(start.next(), "leaves");
}
