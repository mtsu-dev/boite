//! What the bars of the desktop leave of a screen.

use winit::{monitor::MonitorHandle, window::Window};

/// In the pixels of the desktop, which may begin before zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub at: [i32; 2],
    pub size: [u32; 2],
}

impl Area {
    /// The whole screen where the system tells nothing of its bars.
    pub fn of(window: &Window, screen: &MonitorHandle) -> Self {
        let whole = Self::whole(screen);
        left(window, screen).and_then(|left| whole.within(left)).unwrap_or(whole)
    }

    pub fn whole(screen: &MonitorHandle) -> Self {
        Self { at: screen.position().into(), size: screen.size().into() }
    }

    pub fn has(self, point: [i32; 2]) -> bool {
        [0, 1].iter().all(|side| (self.at[*side]..self.end()[*side]).contains(&point[*side]))
    }

    /// The middle of the bar at the top of a window that is there: a person takes it by that.
    pub const fn bar(self) -> [i32; 2] {
        [self.at[0].saturating_add_unsigned(self.size[0] / 2), self.at[1].saturating_add(20)]
    }

    fn end(self) -> [i32; 2] {
        [0, 1].map(|side| self.at[side].saturating_add_unsigned(self.size[side]))
    }

    fn between(from: [i32; 2], to: [i32; 2]) -> Option<Self> {
        let size = [0, 1].map(|side| u32::try_from(to[side].saturating_sub(from[side])).unwrap_or_default());
        (!size.contains(&0)).then_some(Self { at: from, size })
    }

    /// What both have. Some desktops tell what is left of all the screens as one.
    fn within(self, other: Self) -> Option<Self> {
        let (own, its) = (self.end(), other.end());
        Self::between([0, 1].map(|side| self.at[side].max(other.at[side])), [0, 1].map(|side| own[side].min(its[side])))
    }
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "the system tells this only behind its C interface")]
fn left(_: &Window, screen: &MonitorHandle) -> Option<Area> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
    use winit::platform::windows::MonitorHandleExtWindows;
    let mut told = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
    // SAFETY: what it fills says its own size, and a screen that was taken away is refused.
    let is_told = unsafe { GetMonitorInfoW(HMONITOR(screen.hmonitor() as *mut _), &raw mut told) };
    let work = told.rcWork;
    is_told.as_bool().then(|| Area::between([work.left, work.top], [work.right, work.bottom]))?
}

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the screen of the system is known by its address")]
fn left(_: &Window, screen: &MonitorHandle) -> Option<Area> {
    use objc2_app_kit::NSScreen;
    use winit::platform::macos::MonitorHandleExtMacOS;
    // SAFETY: the system keeps its screens, and this is the thread they are told on.
    let known = unsafe { screen.ns_screen()?.cast::<NSScreen>().as_ref() }?;
    let (all, left) = (known.frame(), known.visibleFrame());
    let pixels = |points: f64| (points * screen.scale_factor()).round() as i32;
    let from: [i32; 2] = screen.position().into();
    // It counts from the bottom.
    let above = all.origin.y + all.size.height - left.origin.y - left.size.height;
    let at = [from[0] + pixels(left.origin.x - all.origin.x), from[1] + pixels(above)];
    Area::between(at, [at[0] + pixels(left.size.width), at[1] + pixels(left.size.height)])
}

#[cfg(not(any(windows, target_os = "macos")))]
fn left(window: &Window, _: &MonitorHandle) -> Option<Area> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt},
    };
    // Wayland places the windows itself, and tells nobody.
    let own = window.window_handle().ok()?.as_raw();
    if !matches!(own, RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) {
        return None;
    }
    let (desktop, nth) = x11rb::connect(None).ok()?;
    let root = desktop.setup().roots.get(nth)?.root;
    let name = desktop.intern_atom(true, b"_NET_WORKAREA").ok()?.reply().ok()?.atom;
    let told = desktop.get_property(false, root, name, AtomEnum::CARDINAL, 0, 4).ok()?.reply().ok()?;
    let told: Vec<u32> = told.value32()?.collect();
    let [left, top, wide, tall] = told[..] else { return None };
    let at = [left, top].map(|side| i32::try_from(side).unwrap_or_default());
    Some(Area { at, size: [wide, tall] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_has_what_its_bars_leave() {
        let area = |at, size| Area { at, size };
        let screen = area([-1920, 0], [1920, 1080]);
        for (told, left) in [
            (area([-1920, 0], [1920, 1032]), Some(area([-1920, 0], [1920, 1032]))),
            // One area for two screens, under a bar at the top of both.
            (area([-1920, 30], [3840, 1050]), Some(area([-1920, 30], [1920, 1050]))),
            (area([0, 0], [1920, 1080]), None),
        ] {
            assert_eq!(screen.within(told), left, "{told:?}");
        }
    }
}
