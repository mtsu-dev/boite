//! What is drawn of a film: its picture, and over it what plays it, says where it is and goes elsewhere in it.

use super::{Film, Films, Head, LIGHT, Stands, Told, UNREAD, Which, Wish, shared};
use crate::{
    app::Order,
    phone,
    sheet::{Look, Setter, meta, press, spinner},
    shown::sound::{clock, loud, slide},
    texts::{PAUSE, RETRY, Text},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_META, Theme, icon},
};
use egui::{
    Align2, Color32, CornerRadius, Id, Pos2, Rect, Response, Role, Sense, StrokeKind, Ui, Vec2, WidgetInfo,
    epaint::RectShape, pos2, vec2,
};
use std::{collections::HashMap, sync::Arc};
use web_time::{Duration, Instant};

const PLAY: Text = Text("Play", "Lire");
const LOOK: Text = Text("View {} at full size", "Voir {} en grand");
const NOT_HAD: Text = Text("This video did not come.", "Cette vidéo n'est pas arrivée.");

/// Under what is said on a picture, so that it reads on any.
const SCRIM: Color32 = Color32::from_rgba_premultiplied(3, 3, 4, 140);
const INK: Color32 = Color32::WHITE;
/// The height of the tools at the foot, and their distance from its edges.
const TALL: f32 = 36.0;
const INSET: f32 = 8.0;
/// After so long without a move of the pointer, a film that plays is seen alone.
const STILL: f32 = 2.5;

/// Draws one where it stands in the conversation.
pub fn inline(
    ui: &Ui,
    set: &Setter,
    (id, rect): (Id, Rect),
    told: &Arc<Told>,
    corners: CornerRadius,
    orders: &mut Vec<Order>,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let films = shared(ui.ctx());
    let mut films = films.lock();
    let Films { films, known, .. } = &mut *films;
    let film = films.entry(told.of).or_default();
    let pass = ui.ctx().cumulative_pass_nr();
    film.seen = pass;
    if !told.is_known && !film.is_told && known.contains_key(&told.of) {
        film.is_told = true;
        orders.push(Order::Film(told.of, Wish::Lay));
    }
    ui.painter().rect_filled(rect, corners, set.theme.code);
    // It plays over all of the window: one of the two is enough.
    if film.large > 0 && film.large + 1 >= pass {
        return picture(ui, rect, film, known.get(&told.of), corners);
    }
    lay(ui, set, (rect, id), (film, &**told, corners), known, orders);
    if rect.width().min(rect.height()) > 80.0 {
        let corner = Rect::from_min_size(pos2(rect.right() - 40.0, rect.top() + 10.0), Vec2::splat(30.0));
        let name = set.words.fill(LOOK, &told.name);
        // No finger points at a thing before it presses it.
        let is_near = ui.rect_contains_pointer(rect) || !film.is_on && phone::is_on(ui.ctx());
        let is_seen = is_near || ui.memory(|memory| memory.has_focus(id.with("large")));
        if is_seen {
            let line = Theme::hairline(set.theme.border);
            ui.painter().rect(corner, RADIUS_SM, set.theme.surface_2, line, StrokeKind::Inside);
        }
        if press(ui, id.with("large"), corner, &name, Look::Bare, set.theme).on_hover_text(&name).clicked() {
            orders.push(Order::Film(told.of, Wish::Look(told.clone())));
        }
        if is_seen {
            mark(ui, set, corner.center(), icon::LARGER, 15.0, set.theme.foreground);
        }
    }
}

/// Draws one over all of the window.
pub fn large(ui: &Ui, set: &Setter, rect: Rect, told: &Arc<Told>, orders: &mut Vec<Order>) {
    let films = shared(ui.ctx());
    let mut films = films.lock();
    let Films { films, known, .. } = &mut *films;
    let film = films.entry(told.of).or_default();
    film.large = ui.ctx().cumulative_pass_nr();
    let corners = CornerRadius::same(RADIUS_LG);
    ui.painter().rect_filled(rect, corners, set.theme.code);
    let id = Id::unique(("film large", told.of));
    lay(ui, set, (rect, id), (film, &**told, corners), known, orders);
}

/// Its picture, whole in its place.
fn picture(ui: &Ui, rect: Rect, film: &Film, head: Option<&Result<Head, String>>, corners: CornerRadius) {
    let Some(texture) = &film.texture else { return };
    let made = head.and_then(|head| head.as_ref().ok()).map(|head| vec2(head.size[0] as f32, head.size[1] as f32));
    let made = made.unwrap_or_else(|| texture.resolution_vec2());
    let place = Rect::from_center_size(rect.center(), made * (rect.size() / made).min_elem());
    // Less than a point is no margin.
    let fills = (place.size() - rect.size()).abs().max_elem() < 1.0;
    let (place, corners) = if fills { (rect, corners) } else { (place, CornerRadius::ZERO) };
    if let Some(plays) = &film.plays {
        plays.fills(ui, place, texture.id());
    }
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    ui.painter().add(RectShape::filled(place, corners, INK).with_texture(texture.id(), whole));
}

fn lay(
    ui: &Ui,
    set: &Setter,
    (rect, id): (Rect, Id),
    (film, told, corners): (&mut Film, &Told, CornerRadius),
    known: &mut HashMap<Which, Result<Head, String>>,
    orders: &mut Vec<Order>,
) {
    let (theme, words, of) = (set.theme, set.words, told.of);
    let side = (rect.size().max_elem() * ui.ctx().pixels_per_point()).ceil() as u32;
    let next = film.step(ui.ctx(), of, side, known);
    let middle = rect.center();
    if let Some(Err(why)) = known.get(&of) {
        // Its message has a card for this, and is on its way to it.
        let said = set.text(words.say(UNREAD), Theme::text(Face::Text, TEXT_META, theme.muted), rect.width() - 40.0);
        let place = Align2::CENTER_CENTER.anchor_size(middle, said.size());
        ui.painter().galley(place.min, said, theme.muted);
        label(ui, id, place, words.say(UNREAD)).on_hover_text(why);
        return;
    }
    let heavy = told.bytes.is_some_and(|bytes| bytes > LIGHT);
    match &film.stands {
        Stands::Away if !heavy || film.is_on => {
            film.stands = Stands::Asked;
            orders.push(Order::Film(of, Wish::Fetch));
        }
        Stands::Failed(why) => {
            let (said, again) = (words.say(NOT_HAD), words.say(RETRY));
            let ink = Theme::text(Face::Text, TEXT_META, theme.danger);
            let said = set.text(format!("{said} {why}"), ink, rect.width() - 40.0);
            let place = Align2::CENTER_BOTTOM.anchor_size(middle, said.size());
            label(ui, id, place, said.text());
            ui.painter().galley(place.min, said, theme.danger);
            let name = meta(set, again, theme.foreground);
            let button = Rect::from_center_size(middle + vec2(0.0, 28.0), vec2(name.size().x + 26.0, 30.0));
            if press(ui, id.with("again"), button, again, Look::Outline, theme).clicked() {
                film.stands = Stands::Asked;
                orders.push(Order::Film(of, Wish::Fetch));
            }
            ui.painter().galley(button.center() - name.size() / 2.0, name, theme.foreground);
            return;
        }
        _ => {}
    }

    picture(ui, rect, film, known.get(&of), corners);
    let now = Instant::now();
    let does = words.say(if film.is_on { PAUSE } else { PLAY });
    let whole = press(ui, id.with("whole"), rect, &format!("{does}: {}", told.name), Look::Drawn, theme);
    if whole.clicked() {
        film.turn(now);
        ui.ctx().request_repaint();
    }

    let coming = match &film.stands {
        Stands::Asked => Some(0),
        Stands::Coming(came) => Some(*came),
        // Its first picture is on its way.
        Stands::There(_) => film.texture.is_none().then_some(0),
        _ => None,
    };
    if coming.is_some() && (film.is_on || film.texture.is_none()) {
        round(ui, middle);
        spinner(ui, middle, 11.0, INK);
        if let Some(bytes) = told.bytes.filter(|_| heavy && !matches!(film.stands, Stands::There(_))) {
            let came = format!("{} / {}", words.weight(coming.unwrap_or_default()), words.weight(bytes));
            let said = meta(set, came, INK);
            let place = Rect::from_center_size(middle + vec2(0.0, 48.0), said.size() + vec2(20.0, 8.0));
            ui.painter().rect_filled(place, RADIUS_SM, SCRIM);
            ui.painter().galley(place.center() - said.size() / 2.0, said, INK);
        }
    } else if !film.is_on {
        round(ui, middle);
        // The sign leans to the left of its own middle.
        mark(ui, set, middle + vec2(1.5, 0.0), icon::PLAY, 24.0, INK);
    }

    let loud = id.with("loud");
    let places = [id.with("place"), id.with("does"), loud.with("muted"), loud.with("level")];
    let held = ui.memory(|memory| places.iter().any(|one| memory.has_focus(*one)));
    let still = ui.input(|input| input.pointer.time_since_last_movement());
    let hovered = ui.rect_contains_pointer(rect);
    let is_open = film.plays.is_some() && film.texture.is_some();
    if is_open && (!film.is_on || film.is_held || held || whole.has_focus() || hovered && still < STILL) {
        tools(ui, set, (rect, id), (&mut *film, told), orders);
        if film.is_on && hovered && still < STILL {
            ui.ctx().request_repaint_after(Duration::from_secs_f32(STILL - still + 0.01));
        }
    }
    if let Some(next) = next {
        ui.ctx().request_repaint_after(next);
    }
}

/// What stands at its foot: a button, its line, its time and its sound.
fn tools(ui: &Ui, set: &Setter, (rect, id): (Rect, Id), (film, told): (&mut Film, &Told), orders: &mut Vec<Order>) {
    let (now, words) = (Instant::now(), set.words);
    let strip = Rect::from_min_max(
        pos2(rect.left() + INSET, rect.bottom() - INSET - TALL),
        pos2(rect.right() - INSET, rect.bottom() - INSET),
    );
    ui.painter().rect_filled(strip, RADIUS_LG, SCRIM);
    let middle = strip.center().y;
    // A press on them that misses is not one on the film.
    ui.interact(strip, id.with("foot"), Sense::click() - Sense::FOCUSABLE);

    let does = words.say(if film.is_on { PAUSE } else { PLAY });
    let button = Rect::from_center_size(pos2(strip.left() + 20.0, middle), Vec2::splat(28.0));
    if press(ui, id.with("does"), button, does, Look::Bare, set.theme).clicked() {
        film.turn(now);
        ui.ctx().request_repaint();
    }
    mark(ui, set, button.center(), if film.is_on { icon::PAUSE } else { icon::PLAY }, 16.0, INK);

    let mut right = strip.right() - 6.0;
    if !film.is_silent {
        right = loud::show(ui, set, id.with("loud"), (pos2(right, middle), strip.width()), INK, orders) - 4.0;
    }

    let (second, lasts) = (film.clock.now(now), film.clock.lasts);
    let time = meta(set, format!("{} / {}", clock(second), clock(lasts)), INK);
    right -= time.size().x + 4.0;
    ui.painter().galley(pos2(right, middle - time.size().y / 2.0), time, INK);
    let line = Rect::from_min_max(pos2(button.right() + 10.0, middle - 2.0), pos2(right - 14.0, middle + 2.0));
    if line.width() < 20.0 {
        film.is_held = false;
        return;
    }
    let inks = (Color32::from_white_alpha(70), INK);
    let (goal, is_held) = slide(ui, set, (id.with("place"), line), (second, lasts), (&told.name, true), inks);
    film.is_held = is_held;
    if let Some(goal) = goal.filter(|goal| (goal - second).abs() > 0.005) {
        film.to(goal, now);
        ui.ctx().request_repaint();
    }
}

fn label(ui: &Ui, id: Id, place: Rect, says: &str) -> Response {
    let said = ui.interact(place, id.with("says"), Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, says));
    said
}

/// The ground of the sign in the middle.
fn round(ui: &Ui, center: Pos2) {
    ui.painter().circle_filled(center, 28.0, SCRIM);
}

fn mark(ui: &Ui, set: &Setter, center: Pos2, sign: char, size: f32, ink: Color32) {
    let mark = set.icon(sign, size, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
}
