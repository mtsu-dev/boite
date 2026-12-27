//! What the page of the appearance draws besides its lines: the signs of the themes and of the widths, a conversation in
//! small at each width, and the size of it all.

use super::table;
use crate::{
    app::Order,
    form::{Form, button_wide},
    sheet::{Look, icon_button, press},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{Color32, CursorIcon, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

const ASKED: Text = Text("Why does the build fail on Windows?", "Pourquoi la compilation échoue sous Windows\u{a0}?");
const ANSWERED: Text = Text(
    "The linker cannot find the Windows SDK, so the last step stops. Open a developer prompt, or add the SDK lib folder to LIB, then build again: the code itself compiles.",
    "L'éditeur de liens ne trouve pas le SDK Windows, alors la dernière étape s'arrête. Ouvrez une invite développeur, ou ajoutez le dossier lib du SDK à LIB, puis relancez\u{a0}: le code lui-même compile.",
);
/// Each width as it is kept, what it is called, what comes of it, and its share of the sample.
const WIDTHS: [(&str, Text, Text, f32); 3] = [
    (
        "comfortable",
        Text("Comfortable", "Confortable"),
        Text("Lines stop at an easy reading width.", "Les lignes s'arrêtent à une largeur de lecture confortable."),
        0.5,
    ),
    (
        "wide",
        Text("Wide", "Large"),
        Text("Lines run wider, for code and tables.", "Les lignes vont plus loin, pour le code et les tableaux."),
        0.72,
    ),
    (
        "full",
        Text("Full", "Pleine"),
        Text("Lines fill the whole window.", "Les lignes occupent toute la fenêtre."),
        1.0,
    ),
];

const SMALLER: Text = Text("Smaller", "Plus petit");
const LARGER: Text = Text("Larger", "Plus grand");
const WHOLE: Text = Text("Back to 100%", "Revenir à 100\u{a0}%");
/// In percent.
const ZOOMS: [u64; 10] = [50, 67, 80, 90, 100, 110, 125, 150, 175, 200];

/// The ground of a theme, before its name.
pub fn ground(painter: &Painter, center: Pos2, nth: usize, _: Color32) {
    let place = Rect::from_center_size(center, vec2(12.0, 12.0));
    if nth == 3 {
        let mut fade = Mesh::default();
        let [light, dark] = [false, true].map(|dark| Theme::plain(dark, 0).frame);
        let between = light.lerp_to_gamma(dark, 0.5);
        let corners = [place.left_top(), place.right_top(), place.left_bottom(), place.right_bottom()];
        corners.into_iter().zip([light, between, between, dark]).for_each(|(at, ink)| fade.colored_vertex(at, ink));
        fade.add_triangle(0, 1, 2);
        fade.add_triangle(1, 2, 3);
        painter.add(fade);
        painter.rect_stroke(place, 0, Theme::hairline(Color32::from_gray(128)), StrokeKind::Inside);
        return;
    }
    let of = |dark| Theme::plain(dark, 0).background;
    painter.rect_filled(place, 3, of(nth != 2));
    if nth == 0 {
        let half = vec![place.left_top(), place.right_top(), place.left_bottom()];
        painter.add(Shape::convex_polygon(half, of(false), Stroke::NONE));
    }
    painter.rect_stroke(place, 3, Theme::hairline(Color32::from_gray(128)), StrokeKind::Inside);
}

/// A window and the column of its conversation, before the name of a width.
fn column(painter: &Painter, center: Pos2, nth: usize, ink: Color32) {
    let place = Rect::from_center_size(center, vec2(20.0, 13.0));
    painter.rect_stroke(place, 3, Theme::hairline(ink), StrokeKind::Inside);
    let inside = vec2(16.0 * [0.45, 0.7, 1.0][nth.min(2)], 9.0);
    painter.rect_filled(Rect::from_center_size(center, inside), 1, ink.gamma_multiply(0.55));
}

/// The width of a conversation, and under it one that is as wide as the choice in use, or the one pointed at.
pub fn width(form: &mut Form, name: &str) {
    let words = form.view.set.words;
    let now = table::value(&form.view, "window.look.width").as_str().unwrap_or_default();
    let at = WIDTHS.iter().position(|(id, ..)| *id == now).unwrap_or_default();
    let all: Vec<_> = WIDTHS.iter().enumerate().map(|(nth, (_, name, ..))| (nth, words.say(*name).into())).collect();
    form.signs(column);
    if let Some(chosen) = form.pick(name, words.say(WIDTHS[at].2), &all, at) {
        form.orders.push(Order::Set("window.look.width", WIDTHS[chosen].0.into()));
    }
    let (.., share) = WIDTHS[form.pointed.take().unwrap_or(at)];
    sample(form, share);
}

fn sample(form: &mut Form, share: f32) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let share = form.ui.ctx().animate_value_with_time(form.ui.scope_id().with("share"), share, 0.22);
    let wide = form.wide() - 24.0;
    let column = (wide * share).round();
    let text = |ink| Theme::text(Face::Text, TEXT_META, ink);
    let asked = set.text(set.words.say(ASKED), text(theme.foreground), column * 0.85 - 20.0);
    let answered = set.text(set.words.say(ANSWERED), text(theme.muted), column);
    let tall = asked.size().y + answered.size().y + 14.0 + 24.0;
    let room = form.more(tall + 14.0);
    let ground = room.with_max_y(room.bottom() - 14.0);
    let painter = form.ui.painter();
    painter.rect_filled(ground, RADIUS_MD, theme.background);
    let left = ground.center().x - column / 2.0;
    let size = asked.size() + vec2(20.0, 6.0);
    let bubble = Rect::from_min_size(pos2(left + column - size.x, ground.top() + 12.0), size);
    painter.rect_filled(bubble, RADIUS_MD, theme.surface_3);
    painter.galley(bubble.min + vec2(10.0, 3.0), asked, theme.foreground);
    painter.galley(pos2(left, bubble.bottom() + 8.0), answered, theme.muted);
}

/// How large it all is: a step smaller, back to what it was at first, a step larger.
pub fn zoom(form: &mut Form, name: &str) {
    let (set, words) = (form.view.set, form.view.set.words);
    let now = table::value(&form.view, "window.look.zoom").as_u64().unwrap_or(100);
    let said = words.either(format!("{now}%"), format!("{now}\u{a0}%"));
    let middle = button_wide(set, &said).max(64.0);
    let rect = form.line(name, "", middle + 72.0);
    let theme = set.theme;
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 36.0));
    form.ui.painter().rect(track, RADIUS_MD, theme.frame, Theme::hairline(theme.border), StrokeKind::Inside);
    let smaller = ZOOMS.iter().rev().find(|zoom| **zoom < now);
    let larger = ZOOMS.iter().find(|zoom| **zoom > now);
    let mut to = None;
    let ends =
        [(track.left() + 18.0, icon::MINUS, SMALLER, smaller), (track.right() - 18.0, icon::PLUS, LARGER, larger)];
    for (x, sign, name, zoom) in ends {
        let center = pos2(x, track.center().y);
        if icon_button(form.ui, set, center, sign, 14.0, words.say(name), zoom.is_some()) {
            to = zoom.copied();
        }
    }
    let place = Rect::from_center_size(track.center(), vec2(middle, 30.0));
    let id = form.ui.scope_id().with("zoom");
    let pressed = press(form.ui, id, place, words.say(WHOLE), Look::Bare, theme);
    let said = set.line(said, Theme::text(Face::Text, TEXT_BODY, theme.foreground), middle);
    form.ui.painter().galley(place.center() - said.size() / 2.0, said, theme.foreground);
    if pressed.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(words.say(WHOLE)).clicked() {
        to = Some(100);
    }
    form.orders.extend(to.filter(|to| *to != now).map(|to| Order::Set("window.look.zoom", to.into())));
}
