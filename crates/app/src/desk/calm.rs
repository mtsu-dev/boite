//! What a person set in their system on what moves: how far a notch of the wheel goes, and that nothing else moves.

use crate::wheel::Reach;
use egui::Context;

/// Asks the system again whether things may move. On Linux the desktop says it by itself (`shade.rs`).
#[cfg(windows)]
pub fn follow(ctx: &Context) {
    use windows::Win32::UI::WindowsAndMessaging::SPI_GETCLIENTAREAANIMATION;
    if let Some(moves) = asked(SPI_GETCLIENTAREAANIMATION) {
        crate::motion::hold(ctx, moves == 0);
    }
}

#[cfg(target_os = "macos")]
pub fn follow(ctx: &Context) {
    let ctx = ctx.clone();
    let ask = move || {
        let asked = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "com.apple.universalaccess", "reduceMotion"])
            .output();
        if let Ok(said) = asked {
            crate::motion::hold(&ctx, said.stdout.trim_ascii() == b"1");
        }
    };
    let _ = std::thread::Builder::new().name("calm".into()).spawn(ask);
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn follow(_ctx: &Context) {}

/// How far a line of the wheel goes on a page this tall. Chromium goes 100 points for the three lines of Windows.
#[cfg(windows)]
pub fn reach(_tall: f32) -> Reach {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES};
    let line = |count: u32| count as f32 * 100.0 / 3.0;
    let across = line(asked(SPI_GETWHEELSCROLLCHARS).unwrap_or(3));
    let lines = asked(SPI_GETWHEELSCROLLLINES).unwrap_or(3);
    Reach { points: egui::vec2(across, line(lines)), by_screen: lines == u32::MAX }
}

/// macOS says how many lines a wheel turned, and WebKit has 40 points for each.
#[cfg(target_os = "macos")]
pub fn reach(_tall: f32) -> Reach {
    Reach { points: egui::Vec2::splat(40.0), by_screen: false }
}

/// WebKit goes further on a taller page, and Chromium 120 points, which is what it goes on a large screen.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn reach(tall: f32) -> Reach {
    Reach { points: egui::Vec2::splat(tall.max(1.0).powf(2.0 / 3.0)), by_screen: false }
}

/// One number of the settings of Windows.
#[cfg(windows)]
#[expect(unsafe_code, reason = "the system tells this only behind a pointer")]
fn asked(what: windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_ACTION) -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let (mut said, none) = (0_u32, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    // SAFETY: each number asked for here is 32 bits long, and `said` outlives the call.
    unsafe { SystemParametersInfoW(what, 0, Some((&raw mut said).cast()), none) }.ok()?;
    Some(said)
}
