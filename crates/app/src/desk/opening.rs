//! How the window opens: its icon, its size on this screen or as it was left, and who draws its frame.

use super::{area::Area, bar, brand};
use crate::kept::Kept;
use eframe::egui::{IconData, ViewportBuilder, ViewportInfo};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    window::Window,
};

/// What is needed for the list, a conversation and the panel, and what is lost beyond, in points.
const LEAST: [f64; 2] = [1200.0, 720.0];
const MOST: [f64; 2] = [1600.0, 1000.0];
/// Below this the window cannot be made smaller.
const SMALLEST: [f64; 2] = [880.0, 560.0];
/// Its share of what the screen leaves, and the most it takes of one that is small.
const SHARE: [f64; 2] = [0.70, 0.80];
const ROOM: f64 = 0.92;

/// Where the window was and how large, in points of its screen whatever the size of what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// None where the system keeps it to itself.
    at: Option<[f32; 2]>,
    size: [f32; 2],
    /// It took the whole screen, and goes back to this.
    whole: bool,
    /// How many pixels a point of its screen has: two screens may differ, and only this tells whose point it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scale: Option<f32>,
}

/// A screen: its pixels, those its bars leave, and how many of them a point has.
#[derive(Clone, Copy, Debug)]
struct Screen {
    all: Area,
    left: Area,
    scale: f64,
}

impl Place {
    /// Where it is now. One that is out of sight or takes the whole screen says nothing of where it goes back to.
    pub fn now(before: Option<Self>, window: &ViewportInfo, zoom: f32) -> Option<Self> {
        let is = |state: Option<bool>| state == Some(true);
        if is(window.minimized) || is(window.fullscreen) || window.visible() == Some(false) {
            return before;
        }
        if is(window.maximized) {
            return before.map(|place| Self { whole: true, ..place });
        }
        // What winit is asked for there as the room of a window without a frame is all of it, a row more (`rows`).
        let all = if cfg!(windows) { window.outer_rect } else { window.inner_rect };
        let size = all?.size() * zoom;
        let at = window.outer_rect.map(|all| (all.min.to_vec2() * zoom).into());
        Some(Self { at, size: size.into(), whole: false, scale: window.native_pixels_per_point })
    }

    /// Where it was left the last time.
    pub fn last(folder: &Path) -> Option<Self> {
        let place = Kept::read(folder).0.place?;
        let fits = |(side, least): (f32, f64)| side.is_finite() && f64::from(side) >= least;
        place.size.into_iter().zip(SMALLEST).all(fits).then_some(place)
    }

    /// Its pixels among these screens, no larger than the one it was on. None where a person could not take it by its
    /// bar: that screen may be gone.
    fn among(self, screens: &[Screen]) -> Option<Area> {
        let scale = f64::from(self.scale?);
        let at = self.at?.map(|side| (f64::from(side) * scale).round() as i32);
        let own = Area { at, size: self.size.map(|side| (f64::from(side) * scale) as u32) };
        let screen = screens.iter().find(|screen| screen.all.has(own.bar()))?;
        let size = [0, 1].map(|side| {
            let wanted = (f64::from(self.size[side]) * screen.scale).round() as u32;
            (wanted.min(screen.left.size[side]), wanted > screen.left.size[side])
        });
        // One that is cut goes where all of it is seen. A person may have left the others partly out of sight.
        let at = [0, 1].map(|side| if size[side].1 { screen.left.at[side] } else { at[side] });
        Some(Area { at, size: size.map(|(side, _)| side) })
    }
}

pub fn icon() -> IconData {
    let drawn = image::load_from_memory(brand::own().icon).unwrap_or_default().into_rgba8();
    let (width, height) = drawn.dimensions();
    IconData { rgba: drawn.into_raw(), width, height }
}

/// The window before anybody knows its screen: as it was left, or for `fit` to give it its size.
pub fn window(last: Option<Place>) -> ViewportBuilder {
    let window = ViewportBuilder::default()
        .with_title(brand::own().name)
        // As the menu entry of its packages says, so that both are one in the dock.
        .with_app_id("boite-shell")
        .with_icon(Arc::new(icon()))
        .with_inner_size(last.map_or(LEAST.map(|side| side as f32), |place| place.size))
        .with_min_inner_size(SMALLEST.map(|side| side as f32))
        .with_maximized(last.is_some_and(|place| place.whole));
    let window = match last.and_then(|place| place.at) {
        Some(at) => window.with_position(at),
        None => window,
    };
    match bar::frame() {
        bar::Frame::System => window,
        bar::Frame::Ours => window.with_decorations(false),
        // The three buttons stay, over our bar.
        bar::Frame::Lights => window.with_fullsize_content_view(true).with_title_shown(false),
    }
}

/// Its size where a screen leaves this much, both in points.
fn size(room: [f64; 2]) -> [f64; 2] {
    std::array::from_fn(|side| {
        let wanted = (room[side] * SHARE[side]).clamp(LEAST[side], MOST[side]);
        wanted.min(room[side] * ROOM).max(SMALLEST[side])
    })
}

/// Whether a person can take it by its bar: the screen it was on may be gone.
fn is_there(window: &Window) -> bool {
    let Ok(at) = window.outer_position() else { return true };
    let own = Area { at: at.into(), size: window.inner_size().into() };
    window.available_monitors().any(|screen| Area::whole(&screen).has(own.bar()))
}

/// Puts it back on the screen it was on, and says whether that one is there.
fn back(window: &Window, last: Place) -> bool {
    // Elsewhere the system keeps the places of its windows to itself, or tells them in points of its own.
    let is_told = cfg!(not(target_os = "macos")) && window.outer_position().is_ok();
    if !is_told || last.at.is_none() || last.scale.is_none() {
        return is_there(window);
    }
    let screens = window.available_monitors().map(|screen| Screen {
        all: Area::whole(&screen),
        left: Area::of(window, &screen),
        scale: screen.scale_factor(),
    });
    let Some(own) = last.among(&screens.collect::<Vec<_>>()) else { return false };
    // As `Place::now` tells it.
    let size: [u32; 2] = if cfg!(windows) { window.outer_size() } else { window.inner_size() }.into();
    let is_so = if last.whole {
        window.current_monitor().is_some_and(|screen| Area::whole(&screen).has(own.bar()))
    } else {
        let is_at = window.outer_position().is_ok_and(|at| [at.x, at.y] == own.at);
        is_at && size.iter().zip(own.size).all(|(now, wanted)| now.abs_diff(wanted) <= 1)
    };
    if !is_so {
        // The size comes after the screen, which may have another scale.
        window.set_outer_position(PhysicalPosition::<i32>::from(own.at));
        let _ = window.request_inner_size(PhysicalSize::<u32>::from(own.size));
        if last.whole {
            window.set_maximized(true);
        }
    }
    true
}

/// Gives it its size and puts it in the middle, before it shows, unless it opens as it was left.
pub fn fit(window: &Window, last: Option<Place>) {
    if last.is_some_and(|last| back(window, last)) {
        return;
    }
    let screen = window.current_monitor().or_else(|| window.primary_monitor());
    let Some(screen) = screen.or_else(|| window.available_monitors().next()) else { return };
    let (scale, room) = (screen.scale_factor(), Area::of(window, &screen));
    let own = size(room.size.map(|side| f64::from(side) / scale)).map(|side| (side * scale) as u32);
    let _ = window.request_inner_size(PhysicalSize::<u32>::from(own));
    let middle = [0, 1].map(|side| room.at[side] + (room.size[side].saturating_sub(own[side]) / 2) as i32);
    window.set_outer_position(PhysicalPosition::<i32>::from(middle));
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Rect, pos2, vec2};

    #[test]
    fn it_takes_its_share_of_the_screen() {
        for (screen, wanted) in [
            ([1920.0, 1080.0], [1344.0, 864.0]),
            ([2560.0, 1440.0], [1600.0, 1000.0]),
            ([1366.0, 768.0], [1200.0, 706.56]),
            ([1024.0, 600.0], [942.08, 560.0]),
            ([640.0, 400.0], [880.0, 560.0]),
        ] {
            let found = size(screen);
            assert!(found.iter().zip(wanted).all(|(one, other)| (one - other).abs() < 0.01), "{screen:?}: {found:?}");
        }
    }

    #[test]
    fn it_goes_back_to_its_own_screen_and_no_larger() {
        let screen = |at, size: [u32; 2], scale| {
            let left = Area { at, size: [size[0], size[1] - 40] };
            Screen { all: Area { at, size }, left, scale }
        };
        let (small, large) = (screen([0, 0], [2560, 1440], 1.0), screen([2560, 0], [3840, 2160], 1.5));
        let place = |at, size, scale| Place { at: Some(at), size, whole: false, scale: Some(scale) };
        // The same points are those of either screen, and its scale tells which.
        let left = place([2000.0, 40.0], [1200.0, 800.0], 1.5);
        assert_eq!(left.among(&[small, large]), Some(Area { at: [3000, 60], size: [1800, 1200] }));
        assert_eq!(left.among(&[small]), None, "that screen is gone");
        // The large one was changed for a smaller one, in its place.
        let laptop = screen([0, 0], [1920, 1080], 1.0);
        let wide = place([30.0, 20.0], [2300.0, 900.0], 1.0);
        assert_eq!(wide.among(&[laptop]), Some(Area { at: [0, 20], size: [1920, 900] }));
        let beside = place([1200.0, 20.0], [1000.0, 900.0], 1.0);
        assert_eq!(beside.among(&[laptop]), Some(Area { at: [1200, 20], size: [1000, 900] }), "as a person left it");
        let far = place([f32::MAX, -9e30], [1000.0, 900.0], 1.0);
        assert_eq!(far.among(&[laptop, large]), None);
    }

    #[test]
    fn it_opens_as_it_was_left() {
        let mut window = ViewportInfo {
            inner_rect: Some(Rect::from_min_size(pos2(50.0, 60.0), vec2(500.0, 400.0))),
            outer_rect: Some(Rect::from_min_size(pos2(50.0, 40.0), vec2(500.0, 420.0))),
            native_pixels_per_point: Some(1.5),
            ..ViewportInfo::default()
        };
        // What it shows is twice as large: its points are too.
        let left = Place::now(None, &window, 2.0);
        let size = [1000.0, if cfg!(windows) { 840.0 } else { 800.0 }];
        assert_eq!(left, Some(Place { at: Some([100.0, 80.0]), size, whole: false, scale: Some(1.5) }));
        window.inner_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0)));
        window.maximized = Some(true);
        let whole = Place::now(left, &window, 1.0);
        assert_eq!(whole, left.map(|place| Place { whole: true, ..place }));
        window.minimized = Some(true);
        assert_eq!(Place::now(whole, &window, 1.0), whole);

        let folder = std::env::temp_dir().join(format!("boite-app-place-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(Place::last(&folder), None);
        for (size, found) in [([1000.0, 800.0], true), ([10.0, 800.0], false)] {
            let place = left.map(|place| Place { size, ..place });
            Kept { place, ..Kept::default() }.write(&folder).unwrap();
            assert_eq!(Place::last(&folder).is_some(), found);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
