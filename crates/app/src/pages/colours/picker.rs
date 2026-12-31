//! Where a person picks a colour: a plane of how strong and how light it is, its hue, and the colour as it is written.

use crate::{
    form::{Field, Form},
    sheet::steps,
    texts::Text,
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme, mix},
};
use egui::{
    Color32, CursorIcon, EventFilter, Key, Mesh, Rect, Response, Sense, Stroke, StrokeKind, WidgetInfo,
    ecolor::{hsv_from_rgb, rgb_from_hsv},
    pos2, vec2,
};

const FIELD: Text = Text("{}: saturation and brightness", "{}\u{a0}: saturation et luminosité");
const HUE: Text = Text("Hue", "Teinte");
const HEX: Text = Text("Hex", "Hex");
const WRONG: Text = Text("Use a hex color such as #7AA2F7.", "Saisissez une couleur hexadécimale comme #7AA2F7.");
const PLANE: f32 = 126.0;
const NAME: f32 = 56.0;

/// Its hue, how strong and how light it is, each from 0 to 1.
fn parts(colour: u32) -> [f32; 3] {
    let [_, r, g, b] = colour.to_be_bytes().map(|part| f32::from(part) / 255.0);
    let (hue, strong, light) = hsv_from_rgb([r, g, b]);
    [hue, strong, light]
}

fn whole([hue, strong, light]: [f32; 3]) -> u32 {
    let [r, g, b] = rgb_from_hsv((hue, strong, light)).map(|part| (part * 255.0).round() as u8);
    u32::from_be_bytes([0, r, g, b])
}

/// Gives the colour that the person picked.
pub fn show(form: &mut Form, room: Rect, name: &str, colour: u32, hue: &mut f32) -> Option<u32> {
    let [own, strong, light] = parts(colour);
    if strong > 0.0 {
        *hue = own;
    }
    let words = form.view.set.words;
    let plane = room.with_max_y(room.top() + PLANE);
    let picked = plane_moves(form, plane, &words.fill(FIELD, name), [*hue, strong, light]);
    let bar = Rect::from_min_size(pos2(room.left() + NAME, plane.bottom() + 20.0), vec2(room.width() - NAME, 10.0));
    label(form, room.left(), bar.center().y, words.say(HUE));
    let turned = hue_moves(form, bar, words.say(HUE), *hue);
    if let Some(turned) = turned {
        *hue = turned;
    }
    let turned = turned.map(|turned| whole([turned, strong, light]));
    let line = Rect::from_min_size(pos2(bar.left(), bar.bottom() + 18.0), vec2(bar.width() - 48.0, 36.0));
    label(form, room.left(), line.center().y, words.say(HEX));
    picked.or(turned).or_else(|| write(form, line, name, colour))
}

fn label(form: &Form, left: f32, middle: f32, name: &str) {
    let set = form.view.set;
    let said = set.line(name, Theme::text(Face::Text, TEXT_META, set.theme.muted), NAME);
    form.ui.painter().galley(pos2(left, middle - said.size().y / 2.0), said, set.theme.muted);
}

/// The arrows that were pressed on what has the keyboard, by one step or by ten.
fn arrows(form: &Form, on: &Response, most: f64) -> egui::Vec2 {
    let asked = steps(form.ui, on, Some(0.0..=most));
    if asked != 0 {
        return vec2(asked as f32 * 0.05, 0.0);
    }
    if !on.has_focus() {
        return egui::Vec2::ZERO;
    }
    let filter = EventFilter { horizontal_arrows: true, vertical_arrows: true, ..EventFilter::default() };
    form.ui.memory_mut(|memory| memory.set_focus_lock_filter(on.id, filter));
    form.ui.input(|input| {
        let step = if input.modifiers.shift { 0.1 } else { 0.01 };
        let by = |more, less| input.num_presses(more) as f32 - input.num_presses(less) as f32;
        vec2(by(Key::ArrowRight, Key::ArrowLeft), by(Key::ArrowUp, Key::ArrowDown)) * step
    })
}

fn focused(form: &Form, on: &Response, place: Rect, round: u8) {
    if on.has_focus() {
        let ring = Stroke::new(2.0, form.view.set.theme.accent);
        form.ui.painter().rect_stroke(place.expand(2.0), round, ring, StrokeKind::Outside);
    }
}

fn plane_moves(form: &mut Form, place: Rect, name: &str, [hue, strong, light]: [f32; 3]) -> Option<u32> {
    let held = form.ui.interact(place, form.ui.scope_id().with("plane"), Sense::click_and_drag());
    held.widget_info(|| WidgetInfo::slider(true, f64::from(strong * 100.0).round(), name));
    let pure = mix::rgb(whole([hue, 1.0, 1.0]));
    let mut mesh = Mesh::default();
    square(&mut mesh, place, [Color32::WHITE, pure, pure, Color32::WHITE]);
    square(&mut mesh, place, [Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::BLACK, Color32::BLACK]);
    let painter = form.ui.painter();
    painter.add(mesh);
    let theme = form.view.set.theme;
    // What a page of a card is on rounds its corners.
    let ground = if theme.is_dark() { theme.card } else { theme.surface_2 };
    painter.rect_stroke(place, RADIUS_MD, Stroke::new(4.0, ground), StrokeKind::Outside);
    painter.rect_stroke(place, RADIUS_MD, Theme::hairline(theme.edge), StrokeKind::Inside);
    let at = place.lerp_inside(vec2(strong, 1.0 - light));
    painter.circle_stroke(at, 5.0, Stroke::new(2.0, Color32::WHITE));
    painter.circle_stroke(at, 6.5, Theme::hairline(Color32::BLACK));
    let by = arrows(form, &held, 100.0);
    focused(form, &held, place, RADIUS_MD);
    if let Some(at) = held.interact_pointer_pos().filter(|_| held.is_pointer_button_down_on()) {
        let to = (at - place.min) / place.size();
        return Some(whole([hue, to.x.clamp(0.0, 1.0), 1.0 - to.y.clamp(0.0, 1.0)]));
    }
    held.on_hover_cursor(CursorIcon::Crosshair);
    (by != egui::Vec2::ZERO).then(|| whole([hue, (strong + by.x).clamp(0.0, 1.0), (light + by.y).clamp(0.0, 1.0)]))
}

fn hue_moves(form: &mut Form, place: Rect, name: &str, hue: f32) -> Option<f32> {
    let held = form.ui.interact(place.expand2(vec2(0.0, 8.0)), form.ui.scope_id().with("hue"), Sense::click_and_drag());
    held.widget_info(|| WidgetInfo::slider(true, f64::from(hue * 360.0).round(), name));
    let mut mesh = Mesh::default();
    let of = |part: usize| mix::rgb(whole([part as f32 / 6.0, 1.0, 1.0]));
    for part in 0..6 {
        let [left, right] = [part, part + 1].map(|part| place.left() + place.width() * part as f32 / 6.0);
        let piece = Rect::from_x_y_ranges(left..=right, place.y_range());
        square(&mut mesh, piece, [of(part), of(part + 1), of(part + 1), of(part)]);
    }
    let theme = form.view.set.theme;
    let ground = if theme.is_dark() { theme.card } else { theme.surface_2 };
    let painter = form.ui.painter();
    painter.add(mesh);
    painter.rect_stroke(place, 5, Stroke::new(3.0, ground), StrokeKind::Outside);
    let at = pos2(place.left() + place.width() * hue, place.center().y);
    painter.circle(at, 7.0, theme.foreground, Stroke::new(2.0, theme.background));
    let by = arrows(form, &held, 360.0);
    focused(form, &held, place.expand(3.0), 8);
    if let Some(at) = held.interact_pointer_pos().filter(|_| held.is_pointer_button_down_on()) {
        return Some(((at.x - place.left()) / place.width()).clamp(0.0, 0.997));
    }
    held.on_hover_cursor(CursorIcon::PointingHand);
    let by = by.x + by.y;
    (by != 0.0).then(|| (hue + by).clamp(0.0, 0.997))
}

/// A rectangle whose corners have these colours, from the top left one on.
fn square(mesh: &mut Mesh, place: Rect, colours: [Color32; 4]) {
    let first = mesh.vertices.len() as u32;
    let corners = [place.left_top(), place.right_top(), place.right_bottom(), place.left_bottom()];
    corners.into_iter().zip(colours).for_each(|(at, colour)| mesh.colored_vertex(at, colour));
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first, first + 2, first + 3);
}

/// The colour as it is written, which is taken as soon as its six digits are there.
fn write(form: &mut Form, place: Rect, name: &str, colour: u32) -> Option<u32> {
    let field = format!("{} ({name})", form.view.set.words.say(HEX));
    let done = form.write(place, &field, &mix::written(colour), Field::default());
    let theme = form.view.set.theme;
    let sample = Rect::from_min_size(pos2(place.right() + 12.0, place.top()), vec2(36.0, 36.0));
    form.ui.painter().rect(sample, RADIUS_SM, mix::rgb(colour), Theme::hairline(theme.edge), StrokeKind::Inside);
    let held = form.held(&field).map(str::to_owned);
    if held.as_deref().is_some_and(|text| mix::read(text).is_none()) {
        let said = Theme::text(Face::Text, TEXT_META, theme.danger);
        let said = form.view.set.line(form.view.set.words.say(WRONG), said, place.width() + 48.0);
        form.ui.painter().galley(place.left_bottom() + vec2(0.0, 6.0), said, theme.danger);
    }
    let whole = held.filter(|text| text.trim().trim_start_matches('#').len() == 6);
    done.or(whole).and_then(|text| mix::read(&text))
}
