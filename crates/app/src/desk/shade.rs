//! Whether a Linux desktop is dark. No window hears it there, so the desktop is asked, and says when it changes.

use crate::motion;
use egui::{Context, Theme};
use std::{sync::mpsc::channel, thread, time::Duration};
use zbus::{
    Result,
    blocking::{Proxy, connection::Builder},
    zvariant::{OwnedValue, Value},
};

const NAME: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const SHADE: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");
const MOVES: (&str, &str) = ("org.gnome.desktop.interface", "enable-animations");
/// How long the first picture waits for the answer, so that it has the right colours at once.
const SOON: Duration = Duration::from_millis(60);

/// Has the window look as its desktop, which it does wherever the person chose no colours. Light where nobody says.
pub fn follow(ctx: &Context, bus: Result<Builder<'static>>) {
    let (own, calm) = (ctx.clone(), ctx.clone());
    let wear = move |theme| {
        own.options_mut(|options| options.fallback_theme = theme);
        own.request_repaint();
    };
    wear(Theme::Light);
    let (tell, told) = channel();
    let listen = move || -> Result<()> {
        let bus = bus?.build()?;
        let desk = Proxy::new(&bus, NAME, PATH, SETTINGS)?;
        let changes = desk.receive_signal_with_args("SettingChanged", &[(0, SHADE.0), (1, SHADE.1)])?;
        // `ReadOne` is younger than many desktops.
        let now: OwnedValue = desk.call("Read", &SHADE)?;
        wear(shade(&now));
        let _ = tell.send(());
        // Whether things may move there. A desktop that does not know it has them move.
        if let Ok(moves) = desk.call::<_, _, OwnedValue>("Read", &MOVES) {
            motion::hold(&calm, is_off(&moves));
        }
        for change in changes {
            let (_, _, now): (String, String, OwnedValue) = change.body().deserialize()?;
            wear(shade(&now));
        }
        Ok(())
    };
    // A desktop without the service is no fault.
    let _ = thread::Builder::new().name("shade".into()).spawn(listen);
    let _ = told.recv_timeout(SOON);
}

fn is_off(said: &Value) -> bool {
    match said {
        Value::Value(said) => is_off(said),
        said => matches!(said, Value::Bool(false)),
    }
}

fn shade(said: &Value) -> Theme {
    match said {
        Value::Value(said) => shade(said),
        Value::U32(1) => Theme::Dark,
        _ => Theme::Light,
    }
}
