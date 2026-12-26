//! How the window opens: its icon, its size on this screen, and who draws its frame.

use super::bar;
use eframe::egui::{IconData, ViewportBuilder};
use std::sync::Arc;
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    window::Window,
};

/// What is needed for the list, a conversation and the panel, and what is lost beyond, in points.
const LEAST: [f64; 2] = [1200.0, 720.0];
const MOST: [f64; 2] = [1600.0, 1000.0];
/// Below this the window cannot be made smaller.
const SMALLEST: [f64; 2] = [880.0, 560.0];
/// Its share of the screen, and the most it takes of one that is small.
const SHARE: [f64; 2] = [0.70, 0.80];
const ROOM: f64 = 0.92;

pub fn icon() -> IconData {
    let drawn = image::load_from_memory(include_bytes!("../../icons/boite.png")).unwrap_or_default().into_rgba8();
    let (width, height) = drawn.dimensions();
    IconData { rgba: drawn.into_raw(), width, height }
}

/// The window before anybody knows its screen.
pub fn window() -> ViewportBuilder {
    let window = ViewportBuilder::default()
        .with_title("Boite")
        .with_app_id("boite")
        .with_icon(Arc::new(icon()))
        .with_inner_size(LEAST.map(|side| side as f32))
        .with_min_inner_size(SMALLEST.map(|side| side as f32));
    match bar::frame() {
        bar::Frame::System => window,
        bar::Frame::Ours => window.with_decorations(false),
        // The three buttons stay, over our bar.
        bar::Frame::Lights => window.with_fullsize_content_view(true).with_title_shown(false),
    }
}

/// Its size on a screen of this one, both in points.
fn size(screen: [f64; 2]) -> [f64; 2] {
    std::array::from_fn(|side| {
        let wanted = (screen[side] * SHARE[side]).clamp(LEAST[side], MOST[side]);
        wanted.min(screen[side] * ROOM).max(SMALLEST[side])
    })
}

/// Gives it its size and puts it in the middle, before it shows.
pub fn fit(window: &Window) {
    let screen = window.current_monitor().or_else(|| window.primary_monitor());
    let Some(screen) = screen.or_else(|| window.available_monitors().next()) else { return };
    let (scale, at, all) = (screen.scale_factor(), screen.position(), screen.size());
    let [wide, tall] = size([f64::from(all.width) / scale, f64::from(all.height) / scale]);
    let own = PhysicalSize::new((wide * scale) as u32, (tall * scale) as u32);
    let _ = window.request_inner_size(own);
    let middle = |all: u32, own: u32| (all.saturating_sub(own) / 2) as i32;
    window.set_outer_position(PhysicalPosition::new(
        at.x + middle(all.width, own.width),
        at.y + middle(all.height, own.height),
    ));
}

#[cfg(test)]
mod tests {
    use super::size;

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
}
