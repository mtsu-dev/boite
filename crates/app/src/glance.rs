//! What is left of each account, in a small window that opens over the icon beside the clock while the pointer is on
//! it. It is made at the hover and dropped after: at rest nothing of it is there.

use crate::{
    app::{Order, View},
    desk::Wish,
    limits,
};
use api::accounts::{Quotas, QuotasParams};
use egui::{
    Context, Key, StrokeKind, Ui, Vec2, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, pos2, vec2,
};
use std::time::{Duration, Instant};

const SIZE: Vec2 = vec2(380.0, 460.0);
/// How long the pointer stays on the icon before it opens.
const OPENS: Duration = Duration::from_millis(100);
/// How long it can be away from both, which is what it takes to go from one to the other.
const CLOSES: Duration = Duration::from_millis(300);
/// How old what it says may get while it stays open.
const FRESH: Duration = Duration::from_secs(60);
/// How far it is from the icon, and from the edges of the screen.
const ABOVE: f64 = 12.0;
const BELOW: f64 = 24.0;
const EDGE: f64 = 8.0;

/// A place on the screens, in their pixels: left, top, right and bottom.
pub type Spot = [i32; 4];

#[derive(Default)]
pub struct Glance {
    icon: Spot,
    /// Where the pointer is.
    on_icon: bool,
    inside: bool,
    /// Since it came or left.
    since: Option<Instant>,
    open: bool,
    /// When what it says was asked for.
    read: Option<Instant>,
    /// The pixels of a point on the screen it is on, once it is there.
    points: Option<f32>,
}

impl Glance {
    /// The pointer came on the icon that stands there, or left it.
    pub fn hover(&mut self, icon: Option<Spot>) {
        self.icon = icon.unwrap_or(self.icon);
        self.on_icon = icon.is_some();
        self.since = Some(Instant::now());
    }

    /// Opens it or closes it when that is due, whether the window shows or not. What it says is read when it opens.
    pub fn tend(&mut self, ctx: &Context) -> Option<Order> {
        let left = self.due()?;
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return None;
        }
        if self.open {
            self.close(ctx);
            return None;
        }
        (self.open, self.read) = (true, Some(Instant::now()));
        ctx.request_repaint();
        // A window that hides draws nothing, and this one is drawn by it.
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        Some(asks())
    }

    /// How long until it opens or closes, when it is to.
    fn due(&self) -> Option<Duration> {
        let waits = match (self.open, self.on_icon || self.inside) {
            (false, true) => OPENS,
            (true, false) => CLOSES,
            _ => return None,
        };
        Some(waits.saturating_sub(self.since?.elapsed()))
    }

    fn close(&mut self, ctx: &Context) {
        *self = Self::default();
        ctx.request_repaint();
    }

    /// Whether it is all there is to draw: the window itself is hidden.
    pub fn is_alone(&self, ctx: &Context) -> bool {
        self.open && ctx.input(|input| input.viewport().visible() == Some(false))
    }

    pub fn show(&mut self, view: &View, native: &eframe::Frame, orders: &mut Vec<Order>) {
        if !self.open {
            return;
        }
        let ctx = view.set.ctx;
        let age = self.read.map_or(FRESH, |read| read.elapsed());
        if age >= FRESH {
            self.read = Some(Instant::now());
            orders.push(asks());
        }
        ctx.request_repaint_after(FRESH.saturating_sub(age).max(OPENS));
        let mut builder = ViewportBuilder::default()
            .with_title(view.set.words.say(limits::TITLE))
            .with_inner_size(SIZE)
            .with_resizable(false)
            .with_decorations(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false);
        if let Some((at, points)) = self.place(ctx.zoom_factor(), native) {
            builder = builder.with_position(pos2(at[0] as f32 / points, at[1] as f32 / points));
        }
        let before = orders.len();
        let leaves = ctx.show_viewport_immediate(ViewportId::from_hash_of("glance"), builder, |ui, class| {
            draw(ui, view, orders);
            let (inside, leaves) = ui.input(|input| {
                (input.pointer.has_pointer(), input.key_pressed(Key::Escape) || input.viewport().close_requested())
            });
            if class == ViewportClass::Immediate {
                self.points = Some(ui.ctx().pixels_per_point());
                if self.inside != inside {
                    (self.inside, self.since) = (inside, Some(Instant::now()));
                }
            }
            leaves
        });
        // Its two pages are in the window.
        let goes = orders[before..].iter().any(|order| matches!(order, Order::Setting(..)));
        if goes {
            orders.push(Order::Desk(Wish::Show));
        }
        if goes || leaves {
            self.close(ctx);
        } else if let Some(left) = self.due() {
            ctx.request_repaint_after(left);
        }
    }

    /// Its corner in pixels, on the screen of the icon, and how many of them make a point.
    fn place(&self, zoom: f32, native: &eframe::Frame) -> Option<([f64; 2], f32)> {
        let icon = self.icon.map(f64::from);
        let middle = (icon[0] + icon[2]) / 2.0;
        let screens = native.winit_window()?.available_monitors().map(|screen| {
            let (at, size) = (screen.position().cast::<f64>(), screen.size().cast::<f64>());
            ([at.x, at.y, at.x + size.width, at.y + size.height], screen.scale_factor())
        });
        let has =
            |[left, top, right, bottom]: [f64; 4]| (left..right).contains(&middle) && (top..=bottom).contains(&icon[1]);
        let (screen, scale) = screens.into_iter().find(|(screen, _)| has(*screen))?;
        let size = [f64::from(SIZE.x * zoom) * scale, f64::from(SIZE.y * zoom) * scale];
        Some((corner(middle, [icon[1], icon[3]], size, screen), self.points.unwrap_or(scale as f32 * zoom)))
    }
}

fn asks() -> Order {
    Order::learn::<Quotas>(QuotasParams { refresh: false, request_id: None })
}

/// Over the icon, or under it where there is no room, and never off the screen.
fn corner(middle: f64, icon: [f64; 2], [wide, tall]: [f64; 2], [left, top, right, bottom]: [f64; 4]) -> [f64; 2] {
    let within = |at: f64, from: f64, to: f64| at.min(to - EDGE).max(from + EDGE);
    let over = icon[0] - tall - ABOVE;
    let y = if over >= top { over } else { icon[0] + BELOW.max(icon[1] - icon[0]) };
    [within(middle - wide / 2.0, left, right - wide), within(y, top, bottom - tall)]
}

fn draw(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let place = ui.max_rect();
    let theme = view.set.theme;
    ui.painter().rect(place, 0, theme.surface_2, crate::theme::Theme::hairline(theme.border), StrokeKind::Inside);
    ui.spacing_mut().item_spacing.y = 0.0;
    limits::whole_list(ui, view, SIZE, orders);
}

#[cfg(test)]
mod tests {
    use super::corner;

    const SCREEN: [f64; 4] = [0.0, 0.0, 1920.0, 1080.0];
    const SIZE: [f64; 2] = [380.0, 460.0];

    #[test]
    fn it_stands_over_the_icon_and_stays_on_its_screen() {
        assert_eq!(corner(1000.0, [1040.0, 1080.0], SIZE, SCREEN), [810.0, 568.0]);
        // Beside the clock, at the corner of the screen.
        assert_eq!(corner(1900.0, [1040.0, 1080.0], SIZE, SCREEN), [1532.0, 568.0]);
        // Under a bar at the top, and on a screen at the left of the first one.
        assert_eq!(corner(1000.0, [0.0, 24.0], SIZE, SCREEN), [810.0, 24.0]);
        assert_eq!(corner(-100.0, [1040.0, 1080.0], SIZE, [-1920.0, 0.0, 0.0, 1080.0]), [-388.0, 568.0]);
        // On one too small for it, its top is what is seen.
        assert_eq!(corner(200.0, [380.0, 400.0], SIZE, [0.0, 0.0, 400.0, 400.0]), [10.0, 8.0]);
    }
}
