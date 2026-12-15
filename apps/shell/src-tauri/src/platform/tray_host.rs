//! Whether the desktop shows tray icons at all. On Linux the tray icon goes to
//! a StatusNotifier host when one is registered and to an XEmbed system tray
//! otherwise; with neither, the icon exists but nothing on screen draws it, so
//! a window hidden "to the tray" could never come back.

#[cfg(target_os = "linux")]
pub(crate) fn present() -> bool {
    status_notifier_host() || xembed_tray()
}

/// Windows and macOS always have a notification area or menu bar.
#[cfg(not(target_os = "linux"))]
pub(crate) fn present() -> bool { true }

/// `IsStatusNotifierHostRegistered` of the session bus's watcher: a panel
/// such as KDE, XFCE or waybar, or GNOME with its extension, draws the icons.
#[cfg(target_os = "linux")]
fn status_notifier_host() -> bool {
    use gio::glib::{prelude::ToVariant, VariantTy};
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else { return false };
    bus.call_sync(
        Some("org.kde.StatusNotifierWatcher"),
        "/StatusNotifierWatcher",
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&("org.kde.StatusNotifierWatcher", "IsStatusNotifierHostRegistered").to_variant()),
        Some(VariantTy::new("(v)").expect("(v) is a valid D-Bus signature")),
        gio::DBusCallFlags::NO_AUTO_START,
        500,
        None::<&gio::Cancellable>,
    )
    .ok()
    .and_then(|reply| reply.child_value(0).as_variant())
    .and_then(|value| value.get::<bool>())
    .unwrap_or(false)
}

/// An X11 system tray owns the `_NET_SYSTEM_TRAY_S<screen>` selection.
#[cfg(target_os = "linux")]
fn xembed_tray() -> bool {
    use x11_dl::xlib;
    let Ok(x) = xlib::Xlib::open() else { return false };
    // SAFETY: the display is opened, used and closed here; every call gets it
    // while it is open, and a null display (no X server) returns early.
    unsafe {
        let display = (x.XOpenDisplay)(std::ptr::null());
        if display.is_null() { return false; }
        let screen = (x.XDefaultScreen)(display);
        let name = std::ffi::CString::new(format!("_NET_SYSTEM_TRAY_S{screen}")).expect("an atom name has no NUL");
        let atom = (x.XInternAtom)(display, name.as_ptr(), xlib::True);
        let owned = atom != 0 && (x.XGetSelectionOwner)(display, atom) != 0;
        (x.XCloseDisplay)(display);
        owned
    }
}
