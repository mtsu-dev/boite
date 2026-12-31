//! How long the model thinks: a slider with a stop for each level, and the faster answers beside its name.

use crate::{
    app::{Order, View},
    chip, choices, menu, phone,
    sheet::{Look, press},
    texts::{DEFAULT, EFFORT, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    composer,
    providers::{Choice, Model},
};
use egui::{
    Color32, CursorIcon, Id, Key, Mesh, Modifiers, Pos2, Rect, Response, Role, Sense, Shadow, Stroke, StrokeKind, Ui,
    Vec2, WidgetInfo, lerp, pos2, vec2,
};
use std::f32::consts::{FRAC_PI_2, TAU};

const SPEED: Text = Text("Response speed", "Vitesse de réponse");
const WIDE: f32 = 248.0;
const TRACK: f32 = 34.0;
const THUMB: f32 = 13.0;

/// The levels of a model, and the one a choice is at: none while the agent keeps its own.
pub struct Levels<'a> {
    pub all: &'a [Choice],
    pub at: Option<usize>,
}

impl<'a> Levels<'a> {
    pub fn of(model: &'a Model, choice: &composer::Choice) -> Option<Self> {
        let efforts = model.effort.as_ref().filter(|efforts| !efforts.levels.is_empty())?;
        let level = choices::chosen_effort(model, choice).or(efforts.default.as_deref());
        Some(Self {
            all: &efforts.levels,
            at: efforts.levels.iter().position(|known| Some(known.id.as_str()) == level),
        })
    }

    pub fn name(&self, view: &View, at: Option<usize>) -> &'a str {
        at.map_or(view.set.words.say(DEFAULT), |at| view.set.words.level(&self.all[at]))
    }
}

/// The speed a choice has, or the one it can have.
pub fn speed<'a>(model: &'a Model, choice: &composer::Choice) -> Option<(&'a Choice, bool)> {
    let on = model.speeds.iter().find(|speed| choice.speed.as_ref().and_then(Option::as_ref) == Some(&speed.id));
    on.map(|speed| (speed, true)).or_else(|| Some((model.speeds.first()?, false)))
}

/// The card of the control, while it is open.
pub fn card(
    ui: &Ui,
    view: &View,
    button: &Response,
    model: &Model,
    choice: &composer::Choice,
    orders: &mut Vec<Order>,
) {
    let levels = Levels::of(model, choice);
    let is_phone = phone::is_on(ui.ctx());
    let (sides, high, track) = if is_phone { (16.0, 44.0, 44.0) } else { (12.0, 28.0, TRACK) };
    chip::card(ui, button, view.set.words.say(EFFORT), vec2(sides, 11.0), |ui| {
        let wide = menu::wide(ui, WIDE);
        ui.set_width(wide);
        let head = ui.allocate_response(vec2(wide, high), Sense::hover()).rect;
        if let Some((speed, on)) = speed(model, choice) {
            faster(ui, view, head, speed, on, |speed| {
                orders.push(Order::Choose(composer::Choice { speed, ..choice.clone() }))
            });
        }
        let Some(levels) = &levels else { return };
        ui.add_space(if is_phone { 0.0 } else { 10.0 });
        let track = ui.allocate_response(vec2(wide, track), Sense::hover()).rect;
        if let Some(at) = slide(ui, view, (head, track), levels) {
            let effort = Some(levels.all[at].id.clone());
            orders.push(Order::Choose(composer::Choice { effort, ..choice.clone() }));
        }
    });
}

/// The faster answers of the model, apart from its effort: on or off.
fn faster(ui: &Ui, view: &View, head: Rect, speed: &Choice, on: bool, pick: impl FnOnce(Option<Option<String>>)) {
    let (set, theme) = (view.set, view.set.theme);
    let name = set.words.level(speed);
    let mut ink = if on { theme.accent_text } else { theme.muted };
    let said = set.line(name, Theme::text(Face::Medium, TEXT_META, ink), f32::INFINITY);
    let place = Rect::from_min_size(pos2(head.left() - 2.0, head.center().y - 13.0), vec2(said.size().x + 35.0, 26.0));
    // A finger has all of the head for it.
    let under = if phone::is_on(ui.ctx()) { place.with_min_y(head.top()).with_max_y(head.bottom()) } else { place };
    let pressed = press(ui, ui.scope_id().with("speed"), under, name, Look::Drawn, theme);
    pressed.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    if pressed.hovered() {
        ink = theme.accent_text;
    }
    let ground = if on || pressed.hovered() { theme.accent_soft } else { Color32::TRANSPARENT };
    let edge = if on { theme.accent_edge } else { theme.border };
    ui.painter().rect(place, 13, ground, Theme::hairline(ground.blend(edge)), StrokeKind::Inside);
    let zap = set.icon(if on { icon::ZAP_FILLED } else { icon::ZAP }, 14.0, ink);
    ui.painter().galley(pos2(place.left() + 7.0, place.center().y - 7.0), zap, ink);
    ui.painter().galley(pos2(place.left() + 26.0, place.center().y - said.size().y / 2.0), said, ink);
    if pressed.on_hover_text(set.words.say(SPEED)).clicked() {
        pick(Some((!on).then(|| speed.id.clone())));
    }
}

/// The track, with the name of the level above it. Says which level the person took it to.
fn slide(ui: &Ui, view: &View, (head, track): (Rect, Rect), levels: &Levels) -> Option<usize> {
    let (set, theme, last) = (view.set, view.set.theme, levels.all.len() - 1);
    let id = Id::unique("effort");
    let lever = ui.interact(track, id, Sense::click_and_drag());
    let name = levels.name(view, levels.at);
    lever.widget_info(|| {
        WidgetInfo::slider(true, levels.at.unwrap_or(0) as f64, format!("{}: {name}", set.words.say(EFFORT)))
    });
    if lever.hovered() {
        ui.set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.memory(|memory| memory.focused()) != Some(id) {
        lever.request_focus();
    }
    // From the end of the track to the first stop.
    let end = track.height() / 2.0 - 2.0;
    let stop = |at: usize| {
        let share = if last == 0 { 0.5 } else { at as f32 / last as f32 };
        pos2(lerp(track.left() + end..=track.right() - end, share), track.center().y)
    };
    let under = |pointer: Pos2| {
        let share = (pointer.x - track.left() - end) / (track.width() - end * 2.0);
        (share.clamp(0.0, 1.0) * last as f32).round() as usize
    };
    let held = (lever.dragged() || lever.is_pointer_button_down_on())
        .then(|| lever.interact_pointer_pos().map(under))
        .flatten();
    let hovered = lever.hover_pos().map(under).filter(|at| held.is_none() && Some(*at) != levels.at);
    let at = held.or(levels.at);

    let ink = if hovered.is_some() { theme.suggestion } else { theme.foreground };
    let title = set.line(levels.name(view, hovered.or(at)), Theme::text(Face::Medium, TEXT_BODY, ink), WIDE);
    ui.painter().galley(head.center() - title.size() / 2.0, title, ink);
    ui.painter().rect(
        track,
        track.height() / 2.0,
        theme.active,
        Theme::hairline(theme.active.blend(theme.border)),
        StrokeKind::Inside,
    );
    if let Some(at) = at {
        fill(ui, theme, track, stop(at).x, if last == 0 { 1.0 } else { at as f32 / last as f32 });
    }
    for level in (0..=last).filter(|level| Some(*level) != at) {
        let on = at.is_some_and(|at| level < at);
        let side = if last == 0 { 2.25 } else { 1.5 + 1.5 * level as f32 / last as f32 };
        let ink = if on { Color32::WHITE.gamma_multiply(0.6) } else { theme.suggestion };
        if hovered == Some(level) {
            ui.painter().circle_stroke(
                stop(level),
                6.5,
                Stroke::new(1.5, if on { Color32::WHITE } else { theme.foreground }),
            );
        } else {
            ui.painter().circle_filled(stop(level), side, ink);
        }
    }
    if let Some(at) = at {
        let radius = if held.is_some() { thumb(track) * 0.92 } else { thumb(track) };
        ui.painter().circle(stop(at), radius, Color32::WHITE, Theme::hairline(theme.border));
    }
    moved(ui, &lever, levels.at, last).or_else(|| {
        let left = lever.drag_stopped() || lever.clicked();
        let to = left.then(|| lever.interact_pointer_pos().map(under)).flatten();
        // What a reader of the screen presses has no place, and there is no key to go on with: it takes the next one.
        let is_read = phone::is_on(ui.ctx()) && lever.clicked() && lever.interact_pointer_pos().is_none();
        let next = is_read.then(|| levels.at.map_or(0, |at| (at + 1) % (last + 1)));
        to.or(next).filter(|to| Some(*to) != levels.at)
    })
}

/// Half of what is taken hold of, in a track as tall as this.
fn thumb(track: Rect) -> f32 {
    if track.height() > TRACK { THUMB + 1.0 } else { THUMB }
}

/// Where the arrows take it.
fn moved(ui: &Ui, lever: &Response, at: Option<usize>, last: usize) -> Option<usize> {
    if !lever.has_focus() {
        return None;
    }
    let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let here = at.unwrap_or(0);
    let to = if key(Key::ArrowRight) || key(Key::ArrowUp) {
        (here + 1).min(last)
    } else if key(Key::ArrowLeft) || key(Key::ArrowDown) {
        here.saturating_sub(1)
    } else if key(Key::Home) {
        0
    } else if key(Key::End) {
        last
    } else {
        return None;
    };
    (Some(to) != at).then_some(to)
}

/// The part of the track up to the thumb, which lights up with the level.
fn fill(ui: &Ui, theme: &Theme, track: Rect, to: f32, share: f32) {
    let round = thumb(track);
    let edge = track.height() / 2.0 - round;
    let place = Rect::from_min_max(track.min + Vec2::splat(edge), pos2(to + round, track.bottom() - edge));
    let light = 0.4 + 0.6 * share;
    let shadow = Shadow {
        offset: [0, 0],
        blur: (2.0 + 16.0 * share) as u8,
        spread: 1,
        color: theme.accent.gamma_multiply(0.1 + 0.55 * share),
    };
    ui.painter().add(shadow.as_shape(place, round));
    let (from, end) = (theme.accent.gamma_multiply(light * 0.45), theme.accent.gamma_multiply(light));
    // The ground first: the light of the halo is under it, and must not show through.
    ui.painter().rect_filled(place, round, theme.surface_2.blend(theme.active));
    let color = |x: f32| from.lerp_to_gamma(end, (x - place.left()) / place.width());
    let mut mesh = Mesh::default();
    mesh.colored_vertex(place.center(), color(place.center().x));
    let arc = |middle: f32, first: usize| {
        (first..=first + 24).map(move |step| {
            pos2(middle, place.center().y) + round * Vec2::angled(step as f32 / 48.0 * TAU - FRAC_PI_2)
        })
    };
    let points: Vec<Pos2> = arc(place.right() - round, 0).chain(arc(place.left() + round, 24)).collect();
    for point in &points {
        mesh.colored_vertex(*point, color(point.x));
    }
    for number in 1..=points.len() as u32 {
        mesh.add_triangle(0, number, number % points.len() as u32 + 1);
    }
    ui.painter().add(mesh);
}
