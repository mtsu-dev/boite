//! A word of Boite on the column of the box: what happened, what else is known of it, and what to do about it.

use crate::{
    app::View,
    sheet::{Look, extent, press},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, pad},
    tip,
};
use egui::{Color32, Rect, Response, Role, Sense, Ui, WidgetInfo, accesskit::Live, pos2, vec2};

/// The middle of its title, and where what is under the title begins.
const FIRST: f32 = 26.0;
const UNDER: f32 = 40.0;
const BUTTON: f32 = 30.0;

pub struct Notice<'a> {
    pub sign: (char, Color32),
    pub title: &'a str,
    /// Behind its `i`.
    pub info: Option<&'a str>,
    pub lines: &'a [String],
    pub ways: &'a [Way<'a>],
}

/// Something to do about it.
pub struct Way<'a> {
    pub name: &'a str,
    pub look: Look,
    /// What it does, or why it cannot be done.
    pub hint: &'a str,
    pub off: bool,
}

impl<'a> Way<'a> {
    pub fn new(name: &'a str, look: Look) -> Self {
        Self { name, look, hint: "", off: false }
    }
}

/// Draws it above the bottom of a column. Says how tall it is, and what became of each of its buttons.
pub fn show(ui: &Ui, view: &View, notice: &Notice, column: Rect) -> (f32, Vec<Response>) {
    let (set, theme) = (view.set, view.set.theme);
    let Notice { sign: (sign, ink), title, info, lines, ways } = *notice;
    let room = column.width() - pad::WORDS - pad::IN;
    let named = set.line(title, Theme::text(Face::Title, TEXT_BODY, theme.foreground), room - tip::ROOM);
    let told: Vec<_> =
        lines.iter().map(|line| set.text(line, Theme::text(Face::Text, TEXT_META, theme.subtle), room)).collect();
    let face = |way: &Way| match (way.off, way.look) {
        (true, _) => theme.faint,
        (_, Look::Primary) => theme.accent_ink,
        _ => theme.foreground,
    };
    let names: Vec<_> = ways
        .iter()
        .map(|way| set.line(way.name, Theme::text(Face::Medium, TEXT_META, face(way)), room - 24.0))
        .collect();

    // The buttons follow the words, or are under them when these take the row.
    let head = named.size().x + if info.is_some() { tip::ROOM } else { 0.0 };
    let words = told.iter().map(|line| extent(line, room).x).fold(head, f32::max);
    let wide = names.iter().map(|name| name.size().x + 24.0).sum::<f32>() + 8.0 * names.len().saturating_sub(1) as f32;
    let beside = words + 14.0 + wide <= room;
    let under = UNDER + 2.0 + told.iter().map(|line| line.size().y + 2.0).sum::<f32>();
    let mut rows = vec![0.0_f32];
    for name in &names {
        let (size, last) = (name.size().x + 24.0, rows.last_mut().unwrap());
        if !beside && *last > 0.0 && *last + size > room { rows.push(size + 8.0) } else { *last += size + 8.0 }
    }
    let feet = if beside || ways.is_empty() { 0.0 } else { rows.len() as f32 * (BUTTON + 8.0) };
    let tall = (under + feet + 12.0).max(2.0 * FIRST);
    let place = Rect::from_min_max(pos2(column.left(), column.bottom() - tall), column.max);

    let ground = if ink == theme.danger { theme.surface_2.lerp_to_gamma(ink, 0.08) } else { theme.surface_2 };
    ui.painter().rect_filled(place, RADIUS_LG, ground);
    let whole = ui.interact(place, ui.scope_id().with(("notice", title)), Sense::hover());
    let said = std::iter::once(title).chain(lines.iter().map(String::as_str)).collect::<Vec<_>>().join("\n");
    whole.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    ui.ctx().accesskit_node_builder(whole.id, |node| node.set_live(Live::Polite));
    let mark = set.icon(sign, 16.0, ink);
    ui.painter().galley(
        pos2(place.left() + pad::SIGN - mark.size().x / 2.0, place.top() + FIRST - mark.size().y / 2.0),
        mark,
        ink,
    );
    let left = place.left() + pad::WORDS;
    let after = left + named.size().x;
    ui.painter().galley(pos2(left, place.top() + FIRST - named.size().y / 2.0), named, theme.foreground);
    if let Some(info) = info {
        tip::show(ui, set, pos2(after, place.top() + FIRST), title, &[("", info)]);
    }
    let mut top = place.top() + UNDER;
    for line in told {
        let tall = line.size().y;
        ui.painter().galley(pos2(left, top), line, theme.subtle);
        top += tall + 2.0;
    }

    let start = if beside { left + words + 14.0 } else { left };
    let mut at = pos2(start, if beside { place.top() + FIRST - BUTTON / 2.0 } else { place.top() + under + 4.0 });
    let pressed = ways.iter().zip(names).map(|(way, name)| {
        let size = vec2(name.size().x + 24.0, BUTTON);
        if !beside && at.x > left && at.x + size.x > left + room {
            at = pos2(left, at.y + BUTTON + 8.0);
        }
        let place = Rect::from_min_size(at, size);
        at.x += size.x + 8.0;
        let id = ui.scope_id().with((title, way.name));
        let pressed = if way.off {
            let off = ui.interact(place, id, Sense::hover());
            off.widget_info(|| WidgetInfo::labeled(Role::Button, false, way.name));
            ui.ctx().accesskit_node_builder(off.id, |node| node.set_description(way.hint));
            ui.painter().rect_stroke(place, RADIUS_LG, Theme::hairline(theme.border), egui::StrokeKind::Inside);
            off
        } else {
            press(ui, id, place, way.name, way.look, theme)
        };
        ui.painter().galley(place.center() - name.size() / 2.0, name, face(way));
        if way.hint.is_empty() { pressed } else { pressed.on_hover_text(way.hint) }
    });
    (tall, pressed.collect())
}
