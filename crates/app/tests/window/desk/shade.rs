//! The colours of a desktop and whether things move there, said by a small one on a bus of its own.

use super::{tray::Bus, until};
use app::desk::shade::follow;
use egui::{Context, Theme};
use zbus::{blocking::connection::Builder, zvariant::Value};

const PATH: &str = "/org/freedesktop/portal/desktop";

struct Portal;

#[zbus::interface(name = "org.freedesktop.portal.Settings")]
impl Portal {
    fn read(&self, namespace: String, key: String) -> Value<'static> {
        let is_dark = (&*namespace, &*key) == ("org.freedesktop.appearance", "color-scheme");
        Value::Value(Box::new(Value::U32(is_dark.into())))
    }
}

#[test]
fn a_window_is_dark_as_its_desktop_and_light_where_none_says() {
    let ctx = Context::default();
    let is = |theme| ctx.options(|options| options.fallback_theme) == theme;
    follow(&ctx, Builder::address("unix:path=/nowhere"));
    assert!(is(Theme::Light));

    let Some(bus) = Bus::open() else { return };
    let desk = Builder::address(&*bus.1).unwrap().name("org.freedesktop.portal.Desktop").unwrap();
    let desk = desk.serve_at(PATH, Portal).unwrap().build().unwrap();
    follow(&ctx, Builder::address(&*bus.1));
    until("dark", || is(Theme::Dark));
    let say = |group: &str, name: &str, now: Value<'_>| {
        let changed = (group, name, now);
        desk.emit_signal(None::<&str>, PATH, "org.freedesktop.portal.Settings", "SettingChanged", &changed).unwrap();
    };
    // It asks for no motion while the window is open, then for some again: the colours stay.
    let is_calm = || ctx.style_of(Theme::Dark).animation_time == 0.0;
    assert!(!is_calm());
    for (moves, told) in [(false, "nothing moves"), (true, "things move")] {
        say("org.gnome.desktop.interface", "enable-animations", Value::Bool(moves));
        until(told, || is_calm() != moves);
    }
    say("org.gnome.desktop.interface", "text-scaling-factor", Value::U32(2));
    assert!(is(Theme::Dark));
    say("org.freedesktop.appearance", "color-scheme", Value::U32(2));
    until("light", || is(Theme::Light));
}
