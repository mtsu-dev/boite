//! The bar of the window where the system draws none: it moves the window, its edges pull, and its buttons are at the
//! right. On macOS the three lights stay at the left, over the same bar.

use super::Wish;
use crate::{
    app::Order,
    motion::{self, Comes},
    sheet::{Look, Setter, press},
    texts::{CLOSE, RESTORE, Text},
    theme::{CAPTION_CLOSE, CAPTION_INK, TITLEBAR, Theme},
};
use egui::{
    Area, Color32, Context, CursorIcon, Id, Order as Layer, Rect, ResizeDirection, Sense, Stroke, StrokeKind, Ui,
    ViewportCommand, pos2, vec2,
};

const MINIMIZE: Text = Text("Minimize", "Réduire");
const MAXIMIZE: Text = Text("Maximize", "Agrandir");
/// Of each button: a throw into the corner lands on the last.
const WIDE: f32 = 46.0;
/// Of the sign in it.
const SIGN: f32 = 10.0;
/// How far from an edge it can be pulled, and how much of it is a corner.
const EDGE: f32 = 5.0;
const CORNER: f32 = 14.0;
/// What the three lights of macOS take, and how far they are from the edge.
const LIGHTS: f32 = 80.0;
const LIGHTS_IN: f32 = 16.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Frame {
    /// The system draws it, above the window.
    #[default]
    System,
    Ours,
    /// Ours, but for the buttons of macOS.
    Lights,
}

/// What goes on this system.
pub const fn frame() -> Frame {
    if cfg!(target_os = "macos") { Frame::Lights } else { Frame::Ours }
}

fn id() -> Id {
    Id::unique("frame of the window")
}

/// What the buttons take of the bar at the left and at the right.
pub fn room(ctx: &Context) -> [f32; 2] {
    let full = ctx.input(|input| input.viewport().fullscreen.unwrap_or_default());
    match ctx.data(|data| data.get_temp::<Frame>(id())) {
        Some(Frame::Ours) => [0.0, 3.0 * WIDE],
        Some(Frame::Lights) if !full => [LIGHTS / ctx.zoom_factor(), 0.0],
        _ => [0.0; 2],
    }
}

/// The window under its bar. What covers the page keeps its own buttons there: those of the window stay over it. All of
/// it where the system draws the bar, or there is none.
pub fn below(ctx: &Context) -> Rect {
    let window = ctx.content_rect();
    let top = if room(ctx) == [0.0; 2] { 0.0 } else { TITLEBAR };
    window.with_min_y(window.top() + top)
}

/// The ground of the bar, under all that is on it.
pub fn ground(ui: &Ui, frame: Frame, orders: &mut Vec<Order>) {
    ui.ctx().data_mut(|data| data.insert_temp(id(), frame));
    if frame == Frame::System {
        return;
    }
    let bar = ui.max_rect().with_max_y(TITLEBAR);
    // One that senses a drag would take that of every button on it, which sense none.
    let ground = ui.interact(bar, id().with("ground"), Sense::click());
    if ground.double_clicked() {
        orders.push(Order::Desk(Wish::Maximize));
    }
    let (begins, down, moves) = ui.input(|input| {
        let pointer = &input.pointer;
        (pointer.primary_pressed(), pointer.primary_down(), pointer.is_decidedly_dragging())
    });
    // egui forgets where a click began once it is none, so the bar remembers it.
    let was = ui.data(|data| data.get_temp::<bool>(ground.id)).unwrap_or_default();
    let held = down && if begins { ground.is_pointer_button_down_on() } else { was };
    if held && moves {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    ui.data_mut(|data| data.insert_temp(ground.id, held && !moves));
}

/// The buttons and the edges, over whatever covers the window.
pub fn over(ui: &Ui, set: &Setter, frame: Frame, native: &eframe::Frame, orders: &mut Vec<Order>) {
    match frame {
        Frame::System => {}
        Frame::Lights => native.set_traffic_lights_position(set.ctx, egui::Rangef::new(0.0, TITLEBAR), LIGHTS_IN),
        Frame::Ours => {
            let all = ui.max_rect();
            let (maximized, full) = set.ctx.input(|input| {
                let window = input.viewport();
                (window.maximized.unwrap_or_default(), window.fullscreen.unwrap_or_default())
            });
            buttons(set, all, maximized, orders);
            if !maximized && !full {
                edges(set, all);
            }
        }
    }
}

fn buttons(set: &Setter, all: Rect, maximized: bool, orders: &mut Vec<Order>) {
    let (theme, words) = (set.theme, set.words);
    let place = Rect::from_min_max(pos2(all.right() - 3.0 * WIDE, all.top()), pos2(all.right(), TITLEBAR));
    let area = Area::new(id().with("buttons")).order(Layer::Tooltip).fixed_pos(place.min).constrain(false);
    motion::comes(set.ctx, id().with("buttons"), Comes::AtOnce);
    area.show(set.ctx, |ui| {
        ui.allocate_rect(place, Sense::hover());
        let middle = if maximized { RESTORE } else { MAXIMIZE };
        let all = [(MINIMIZE, Wish::Minimize), (middle, Wish::Maximize), (CLOSE, Wish::Close)];
        for (nth, (name, wish)) in all.into_iter().enumerate() {
            let ground = Rect::from_min_size(place.min + vec2(nth as f32 * WIDE, 0.0), vec2(WIDE, TITLEBAR));
            let pressed = press(ui, id().with(nth), ground, words.say(name), Look::Drawn, theme);
            let closes = wish == Wish::Close;
            let ink = if pressed.hovered() && closes { CAPTION_INK } else { theme.foreground };
            if pressed.hovered() {
                let over = if closes { CAPTION_CLOSE } else { theme.hover };
                ui.painter().rect_filled(ground, 0, over);
            }
            sign(ui, Rect::from_center_size(ground.center(), vec2(SIGN, SIGN)), nth, maximized, ink);
            if pressed.on_hover_cursor(CursorIcon::Default).on_hover_text(words.say(name)).clicked() {
                orders.push(Order::Desk(wish));
            }
        }
    });
}

/// The sign of a button, in lines of one point.
fn sign(ui: &Ui, at: Rect, nth: usize, maximized: bool, ink: Color32) {
    let (paint, line) = (ui.painter(), Stroke::new(1.0, ink));
    let square = |rect: Rect| {
        paint.rect_stroke(rect, 0, line, StrokeKind::Inside);
    };
    match nth {
        0 => {
            paint.hline(at.x_range(), at.center().y + 0.5, line);
        }
        1 if maximized => {
            square(Rect::from_min_max(at.min + vec2(0.0, 2.0), at.max - vec2(2.0, 0.0)));
            let back =
                [at.left_top() + vec2(2.0, 2.0), at.left_top() + vec2(2.0, 0.5), at.right_top() + vec2(-0.5, 0.5)];
            let down = [at.right_bottom() - vec2(0.5, 2.5), at.right_bottom() - vec2(2.0, 2.5)];
            paint.line(back.into_iter().chain(down).collect(), line);
        }
        1 => square(at),
        _ => {
            paint.line_segment([at.left_top(), at.right_bottom()], line);
            paint.line_segment([at.right_top(), at.left_bottom()], line);
        }
    }
}

/// The edges and the corners, each a thin place of its own over the rest.
fn edges(set: &Setter, all: Rect) {
    use ResizeDirection::{East, North, NorthEast, NorthWest, South, SouthEast, SouthWest, West};
    let (left, right, top, bottom) = (all.left(), all.right(), all.top(), all.bottom());
    let place = |x: [f32; 2], y: [f32; 2]| Rect::from_min_max(pos2(x[0], y[0]), pos2(x[1], y[1]));
    let (wide, tall) = ([left + CORNER, right - CORNER], [top + CORNER, bottom - CORNER]);
    let ([west, east], [north, south]) =
        ([[left, left + EDGE], [right - EDGE, right]], [[top, top + EDGE], [bottom - EDGE, bottom]]);
    let corner = |x: f32, y: f32| {
        let inside = |at: f32, low: f32| if at == low { [at, at + 2.0 * EDGE] } else { [at - 2.0 * EDGE, at] };
        place(inside(x, left), inside(y, top))
    };
    for (nth, (rect, way, cursor)) in [
        (place(wide, north), North, CursorIcon::ResizeNorth),
        (place(wide, south), South, CursorIcon::ResizeSouth),
        (place(west, tall), West, CursorIcon::ResizeWest),
        (place(east, tall), East, CursorIcon::ResizeEast),
        (corner(left, top), NorthWest, CursorIcon::ResizeNorthWest),
        // Close is there, and keeps all but the very edge.
        (place([right - 3.0, right], [top, top + 3.0]), NorthEast, CursorIcon::ResizeNorthEast),
        (corner(left, bottom), SouthWest, CursorIcon::ResizeSouthWest),
        (corner(right, bottom), SouthEast, CursorIcon::ResizeSouthEast),
    ]
    .into_iter()
    .enumerate()
    {
        let area = Area::new(id().with(("edge", nth))).order(Layer::Tooltip).fixed_pos(rect.min).constrain(false);
        area.show(set.ctx, |ui| {
            let edge = ui.allocate_rect(rect, Sense::drag()).on_hover_cursor(cursor);
            if edge.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(way));
            }
        });
    }
    if cfg!(target_os = "linux") {
        // Nothing else tells the window from what is behind it.
        let line = Theme::hairline(set.theme.edge);
        set.ctx.layer_painter(egui::LayerId::new(Layer::Tooltip, id())).rect_stroke(all, 0, line, StrokeKind::Inside);
    }
}
