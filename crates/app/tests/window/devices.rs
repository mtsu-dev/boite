//! A person at the phones and the emulators of the machine.

use super::{Core, Window, speed::left_alone};
use egui::{Key, Modifiers};
use std::{path::Path, time::Duration};

#[cfg(unix)]
#[path = "devices/phone.rs"]
mod phone;

impl Window<'_> {
    /// Opens the surface from the launcher.
    fn phones(&mut self) {
        self.click("The bikes");
        self.see("Worked for");
        self.click("Panel");
        self.key(Modifiers::NONE, Key::D);
    }
}

#[test]
fn a_tool_that_is_missing_is_named() {
    let nowhere = |home: &Path| vec![("ANDROID_HOME", home.join("nowhere").display().to_string())];
    let Some(core) = Core::among("no-devices", 0, nowhere) else { return };
    core.conversation("The bikes", "Here");
    let mut window = core.window();
    window.phones();
    window.see("No device is open in this conversation.");
    window.see("Android: Android Studio is not installed on");
    if cfg!(not(target_os = "macos")) {
        window.see("iOS: iOS Simulators run only on a Mac with Xcode.");
    }
    // A core that just began has news for a while.
    let rests = (0..5).any(|_| left_alone(&mut window, Duration::from_secs(3)) <= 1);
    assert!(rests, "a list that is still asks for frames");
}
