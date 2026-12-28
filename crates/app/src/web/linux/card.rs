//! Who draws the pages: the graphics card where it was seen to do it, else the processor.
//!
//! WebKit has three ways. The one that it takes by itself puts the page on the screen with the card, which ends the
//! program of a page that is on no screen: GTK has no OpenGL there. So a page is drawn by the card and handed over
//! through memory, or drawn by the processor, and what a person set for other programs never brings the first way back.

use std::{
    ffi::{OsStr, OsString},
    fs,
    os::unix::process::ExitStatusExt,
    process::ExitStatus,
    sync::atomic::{AtomicBool, Ordering},
};

const OFF: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
const ON: &str = "WEBKIT_FORCE_DMABUF_RENDERER";
const BY_MEMORY: &str = "WEBKIT_DMABUF_RENDERER_FORCE_SHM";
pub const OURS: [&str; 3] = [OFF, ON, BY_MEMORY];
/// The first NVIDIA driver that was seen to draw them.
const NVIDIA_SINCE: u32 = 620;
/// How a program is ended from outside.
const KILLED: i32 = 9;

/// The card did not draw a page in this window, so it is not asked again.
static FAILED: AtomicBool = AtomicBool::new(false);
/// A page did not show in time once. One whose script is busy for as long does not either, whoever draws.
static WAS_STUCK: AtomicBool = AtomicBool::new(false);

/// What the program of the pages is told of this.
pub fn chosen(var: impl Fn(&str) -> Option<OsString>) -> &'static [(&'static str, &'static str)] {
    let driver = fs::read_to_string("/proc/driver/nvidia/version").ok();
    ways(!FAILED.load(Ordering::Acquire) && draws(var, driver.as_deref()))
}

const fn ways(card: bool) -> &'static [(&'static str, &'static str)] {
    // WebKit turns it off by itself with the driver of NVIDIA, hence the first.
    if card { &[(ON, "1"), (BY_MEMORY, "1")] } else { &[(OFF, "1")] }
}

fn draws(var: impl Fn(&str) -> Option<OsString>, driver: Option<&str>) -> bool {
    let set = |name| var(name).map(|value| value != "0");
    let backend = var("GDK_BACKEND");
    let wayland = var("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty())
        && backend.as_deref().and_then(OsStr::to_str).is_none_or(|backend| backend.contains("wayland"));
    let version = |text: &str| text.split_whitespace().find_map(|word| word.split_once('.')?.0.parse::<u32>().ok());
    // On X11 WebKit gets no memory from the card, and the page stays empty.
    wayland
        && match (set(OFF), set(ON)) {
            (Some(true), _) | (_, Some(false)) => false,
            (Some(false), _) | (_, Some(true)) => true,
            (None, None) => driver.and_then(version).is_some_and(|major| major >= NVIDIA_SINCE),
        }
}

/// Whether the program ended because of the card, and is to start again. The next one then has the processor draw, or
/// the card once more after a first page that was only late.
pub fn failed(asked: &[(&str, &str)], ended: ExitStatus) -> bool {
    let is_late = ended.code() == Some(page::STUCK);
    if asked != ways(true) || !is_late && ended.signal().is_none_or(|signal| signal == KILLED) {
        return false;
    }
    is_late && !WAS_STUCK.swap(true, Ordering::AcqRel) || !FAILED.swap(true, Ordering::AcqRel)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NVIDIA: &str = "NVRM version: NVIDIA UNIX x86_64 Kernel Module  620.85  Tue Nov 10 18:21:19 UTC 2026\n";
    const WAYLAND: (&str, &str) = ("WAYLAND_DISPLAY", "wayland-1");

    fn card(set: &[(&str, &str)], driver: Option<&str>) -> bool {
        draws(|name| set.iter().find(|(key, _)| *key == name).map(|(_, value)| value.into()), driver)
    }

    #[test]
    fn a_page_is_drawn_by_the_card_where_it_was_seen_to_do_it() {
        assert!(card(&[WAYLAND], Some(NVIDIA)));
        assert!(card(&[WAYLAND, ("GDK_BACKEND", "wayland,x11")], Some(NVIDIA)));
        assert!(!card(&[], Some(NVIDIA)), "on X11");
        assert!(!card(&[WAYLAND, ("GDK_BACKEND", "x11")], Some(NVIDIA)), "on X11 by choice");
        assert!(!card(&[WAYLAND], Some(&NVIDIA.replace("620.85", "595.10"))));
        assert!(!card(&[WAYLAND], Some("")), "a driver that does not say its version");
        assert!(!card(&[WAYLAND], None), "another card");
    }

    #[test]
    fn what_a_person_set_says_who_draws_and_never_ends_the_pages() {
        // What the issue about the web window has people set.
        let three = [WAYLAND, (OFF, "0"), (ON, "1"), ("__NV_DISABLE_EXPLICIT_SYNC", "1")];
        assert!(card(&three, None));
        assert!(!card(&three[1..], Some(NVIDIA)), "on X11 no page would come");
        assert!(!card(&[WAYLAND, (OFF, "1")], Some(NVIDIA)));
        assert!(!card(&[WAYLAND, (ON, "0")], Some(NVIDIA)));
        // Whoever draws, it is through memory.
        assert!(ways(true).contains(&(BY_MEMORY, "1")) && ways(false).contains(&(OFF, "1")));
    }

    #[test]
    fn a_card_that_fails_is_asked_once() {
        let [stuck, aborted, closed, killed] = [page::STUCK << 8, 6, 0, KILLED].map(ExitStatus::from_raw);
        for other in [closed, killed] {
            assert!(!failed(ways(true), other), "its window let go of it");
        }
        assert!(!failed(ways(false), aborted), "the processor drew");
        assert!(failed(ways(true), stuck));
        assert!(!FAILED.load(Ordering::Acquire), "its first page may only have been late");
        assert!(failed(ways(true), stuck), "the second one was too");
        assert!(!failed(ways(true), aborted), "it was told before");
        assert_eq!(chosen(|_| Some("1".into())), ways(false));
    }
}
