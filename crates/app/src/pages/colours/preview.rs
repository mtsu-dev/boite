//! A palette in small: the picture of its tile, and a conversation in its colours.

use crate::{
    form::Form,
    sheet::Setter,
    texts::{NEEDS_YOU, Text},
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme},
};
use egui::{Color32, CornerRadius, Painter, Rect, Role, Sense, StrokeKind, WidgetInfo, pos2, vec2};

const SAMPLE: &str = "Aa";
const ABOUT: Text = Text("Preview of a conversation", "Aperçu d'une conversation");
const IN_USE: Text = Text("In use: {}", "En cours\u{a0}: {}");
const TRYING: Text = Text("Preview: {}, not saved", "Aperçu\u{a0}: {}, non enregistré");
const THREAD: Text = Text("Fix the login form", "Corriger le formulaire de connexion");
const OTHER: Text = Text("Update the docs", "Mettre à jour la doc");
const MESSAGE: Text =
    Text("The login form drops the password on submit.", "Le formulaire de connexion perd le mot de passe à l'envoi.");
const REPLY: Text = Text(
    "Found it: the form resets before it sends. Fixed, with a test.",
    "Trouvé\u{a0}: le formulaire se vide avant d'envoyer. Corrigé, avec un test.",
);
const TALL: f32 = 128.0;
const SMALL: f32 = 12.0;

/// The frame with its accent, a word on the ground, how things stand, and the box with its button.
pub fn tile(painter: &Painter, place: Rect, theme: &Theme) {
    let wide = place.width();
    let side = place.with_max_x(place.left() + wide * 0.2);
    painter.rect_filled(place, RADIUS_SM, theme.background);
    let corners = CornerRadius { nw: RADIUS_SM, sw: RADIUS_SM, ne: 0, se: 0 };
    painter.rect_filled(side, corners, theme.frame);
    painter.circle_filled(pos2(side.center().x, side.top() + wide * 0.155), wide * 0.035, theme.accent);
    let inside = Rect::from_min_max(
        pos2(side.right() + wide * 0.08, place.top() + wide * 0.08),
        place.max - vec2(wide * 0.08, wide * 0.07),
    );
    // The line of the web interface is as high as its letters, from the top of what is inside.
    let font = Theme::text(Face::Title, wide * 0.21, theme.foreground).font_id;
    let middle = inside.min + vec2(0.0, wide * 0.105);
    painter.text(middle, egui::Align2::LEFT_CENTER, SAMPLE, font, theme.foreground);
    for (nth, ink) in [theme.success, theme.live, theme.danger].into_iter().enumerate() {
        let at = inside.right_top() + vec2(-wide * 0.0275, wide * (0.0375 + 0.08 * nth as f32));
        painter.circle_filled(at, wide * 0.0275, ink);
    }
    let bar = inside.with_min_y(inside.bottom() - wide * 0.14);
    let edge = Theme::hairline(theme.foreground.gamma_multiply(0.16));
    painter.rect(bar, bar.height() / 2.0, theme.surface_2, edge, StrokeKind::Inside);
    let line = vec2((bar.width() - wide * 0.07) * 0.45, 2.0);
    let line = Rect::from_min_size(bar.left_center() + vec2(wide * 0.05, -1.0), line);
    painter.rect_filled(line, 1, theme.foreground.gamma_multiply(0.4));
    painter.circle_filled(bar.right_center() - vec2(wide * 0.07, 0.0), wide * 0.05, theme.accent);
    painter.rect_stroke(place, RADIUS_SM, Theme::hairline(theme.edge), StrokeKind::Inside);
}

/// The box where a person writes.
fn writes(painter: &Painter, place: Rect, (ground, edge): (Color32, Color32), theme: &Theme) {
    let round = place.height() / 2.0;
    painter.rect(place, round, ground, Theme::hairline(edge), StrokeKind::Inside);
    let line = Rect::from_min_size(place.left_center() + vec2(round, -1.0), vec2(place.width() * 0.4, 2.0));
    painter.rect_filled(line, 1, theme.foreground.gamma_multiply(0.45));
    painter.circle_filled(place.right_center() - vec2(round, 0.0), round - 2.0, theme.accent);
}

/// A conversation in the colours of a palette, and under it which one it is.
pub fn show(form: &mut Form, theme: &Theme, name: &str, tried: bool) {
    let set = form.view.set;
    let words = set.words;
    let room = form.more(TALL + 12.0 + 36.0);
    let scene = Rect::from_min_size(room.min + vec2(0.0, 12.0), vec2(room.width(), TALL));
    let told = form.ui.interact(scene, form.ui.scope_id().with("scene"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Image, true, format!("{}: {name}", words.say(ABOUT))));
    let painter = form.ui.painter().with_clip_rect(scene.intersect(form.ui.clip_rect()));
    let (side, page) = scene.split_left_right_at_fraction(0.38);
    painter.rect_filled(scene, RADIUS_MD, theme.background);
    let corners = CornerRadius { nw: RADIUS_MD, sw: RADIUS_MD, ne: 0, se: 0 };
    painter.rect_filled(side, corners, theme.frame);
    painter.vline(side.right(), side.y_range(), Theme::hairline(theme.frame_edge));
    list(&painter, set, side.shrink(8.0), theme);
    talk(&painter, set, page.shrink2(vec2(12.0, 8.0)), theme);
    painter.rect_stroke(scene, RADIUS_MD, Theme::hairline(theme.frame_edge), StrokeKind::Inside);

    let said = words.fill(if tried { TRYING } else { IN_USE }, name);
    let ink = if tried { set.theme.foreground } else { set.theme.muted };
    let said = set.line(said, Theme::text(Face::Text, TEXT_META, ink), room.width());
    let at = pos2(room.left(), scene.bottom() + 8.0);
    let line = form.ui.interact(Rect::from_min_size(at, said.size()), form.ui.scope_id().with("on"), Sense::hover());
    line.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.text()));
    form.ui.painter().galley(at, said, ink);
}

fn small(set: &Setter, text: Text, ink: Color32, wide: f32) -> std::sync::Arc<egui::Galley> {
    set.line(set.words.say(text), Theme::text(Face::Text, SMALL, ink), wide)
}

/// The list with the conversation that is open, and one that waits.
fn list(painter: &Painter, set: &Setter, place: Rect, theme: &Theme) {
    let row = Rect::from_min_size(place.min, vec2(place.width(), 26.0));
    painter.rect_filled(row, RADIUS_SM, theme.selection);
    let open = small(set, THREAD, theme.foreground, row.width() - 12.0);
    painter.galley(row.left_center() + vec2(6.0, -open.size().y / 2.0), open, theme.foreground);
    let row = row.translate(vec2(0.0, 28.0));
    let waits = small(set, NEEDS_YOU, theme.foreground, f32::INFINITY);
    let size = vec2(waits.size().x + 22.0, 18.0);
    let pill = Rect::from_min_size(pos2(row.right() - 6.0 - size.x, row.center().y - 9.0), size);
    let other = small(set, OTHER, theme.muted, pill.left() - row.left() - 12.0);
    painter.galley(row.left_center() + vec2(6.0, -other.size().y / 2.0), other, theme.muted);
    painter.rect_filled(pill, 9, theme.accent.gamma_multiply(0.2));
    painter.circle_filled(pill.left_center() + vec2(9.0, 0.0), 3.0, theme.accent);
    painter.galley(pill.left_center() + vec2(16.0, -waits.size().y / 2.0), waits, theme.foreground);
}

/// What was asked, what was answered, and the box.
fn talk(painter: &Painter, set: &Setter, place: Rect, theme: &Theme) {
    let asked = small(set, MESSAGE, theme.foreground, place.width() * 0.85 - 18.0);
    let size = asked.size() + vec2(18.0, 8.0);
    let bubble = Rect::from_min_size(pos2(place.right() - size.x, place.top()), size);
    painter.rect(bubble, RADIUS_MD, theme.surface_2, Theme::hairline(theme.border), StrokeKind::Inside);
    painter.galley(bubble.min + vec2(9.0, 4.0), asked, theme.foreground);
    let answered = small(set, REPLY, theme.foreground, place.width());
    painter.galley(pos2(place.left(), bubble.bottom() + 6.0), answered, theme.foreground);
    let bar = place.with_min_y(place.bottom() - 22.0);
    writes(painter, bar, (theme.card, theme.border), theme);
}
