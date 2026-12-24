//! A sheet on the screen: what is painted, and what can be pressed.

use super::{Act, Look, Piece, Setter, Sheet, Sign, TOOL, part, press, spinner};
use crate::{
    app::Order,
    logo, menu, state,
    texts::Text,
    theme::{self, TEXT_META, Theme},
    words::Words,
};
use api::Time;
use egui::{
    Color32, CursorIcon, FontId, Id, Painter, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    text_selection::LabelSelectionState, vec2,
};
use std::time::Duration;

const IS_COPIED: Text = Text("Copied", "Copié");

impl Sheet {
    /// Draws it for who only looks.
    pub fn paint(&self, painter: &Painter, origin: Pos2) {
        let by = origin.to_vec2();
        for piece in &self.pieces {
            match piece {
                Piece::Fill { rect, corners, fill, edge } => {
                    painter.rect(rect.translate(by), *corners, *fill, Theme::hairline(*edge), StrokeKind::Inside);
                }
                Piece::Mark { at, galley } | Piece::Text { at, galley } => {
                    painter.galley(*at + by, galley.clone(), Color32::PLACEHOLDER);
                }
                Piece::Press { .. }
                | Piece::Aside { .. }
                | Piece::Picture { .. }
                | Piece::Tool { .. }
                | Piece::Sign { .. }
                | Piece::Clock { .. }
                | Piece::Spin { .. } => {}
            }
        }
    }

    /// Draws it, and says what was pressed.
    pub fn draw(&self, ui: &Ui, id: Id, origin: Pos2, orders: &mut Vec<Order>) {
        let theme = Theme::of(ui.ctx());
        let by = origin.to_vec2();
        for (number, piece) in self.pieces.iter().enumerate() {
            match piece {
                Piece::Fill { rect, corners, fill, edge } => {
                    ui.painter().rect(rect.translate(by), *corners, *fill, Theme::hairline(*edge), StrokeKind::Inside);
                }
                Piece::Mark { at, galley } => {
                    ui.painter().galley(*at + by, galley.clone(), Color32::PLACEHOLDER);
                }
                Piece::Text { at, galley } => {
                    let rect = Rect::from_min_size(*at + by, galley.size());
                    let said = ui.interact(rect, id.with(number), Sense::click_and_drag() - Sense::FOCUSABLE);
                    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text()));
                    if said.hovered() {
                        ui.set_cursor_icon(CursorIcon::Text);
                    }
                    LabelSelectionState::label_text_selection(
                        ui,
                        &said,
                        rect.min,
                        galley.clone(),
                        Color32::PLACEHOLDER,
                        Stroke::NONE,
                    );
                }
                Piece::Press { rect, name, look, order } => {
                    let pressed = press(ui, id.with(number), rect.translate(by), name, *look, theme);
                    if pressed.clicked() {
                        orders.push(order.clone());
                    }
                }
                Piece::Tool { center, icon, name, act, words } => {
                    let set = Setter { ctx: ui.ctx(), theme, words };
                    tool(ui, &set, id.with(number), *center + by, (*icon, name), act, orders);
                }
                Piece::Sign { at, sign } => match sign {
                    Sign::Agent(id, name) => {
                        let set = Setter { ctx: ui.ctx(), theme, words: Words::of("en") };
                        logo::show(ui, &set, id, name, *at + by, 14.0);
                    }
                    Sign::State(state) => {
                        state::mark(ui, &Setter { ctx: ui.ctx(), theme, words: Words::of("en") }, *state, *at + by);
                    }
                    Sign::Mochi(face) => orders.extend(face.small(ui, *at + by).map(Order::Portrait)),
                },
                Piece::Picture { rect, picture, corners, fills } => {
                    if picture.paint(ui, rect.translate(by), *corners, *fills) {
                        orders.push(Order::Fetch(*picture));
                    }
                }
                Piece::Clock { anchor, at, since, ink, words, turns } => {
                    let gone = (Time::now().0 - since.0).max(0);
                    let said = words.lasted(gone as f32 / 1000.0);
                    let said = ui.painter().text(*at + by, *anchor, said, FontId::proportional(TEXT_META), *ink);
                    if *turns {
                        spinner(ui, said.right_center() + vec2(14.0, 0.0), 5.0, theme.accent_text);
                    }
                    ui.ctx().request_repaint_after(Duration::from_millis(1000 - gone as u64 % 1000));
                }
                Piece::Spin { at } => spinner(ui, *at + by, 5.0, theme.accent_text),
                Piece::Aside { over, sheet } => {
                    let id = id.with(number);
                    let held = ui.memory(egui::Memory::focused);
                    let held = held.is_some_and(|held| (0..sheet.pieces.len()).any(|number| id.with(number) == held));
                    let mut aside = part(ui, id.with("aside"), ui.clip_rect());
                    if !held && !ui.rect_contains_pointer(over.translate(by)) {
                        aside.set_opacity(0.0);
                    }
                    sheet.draw(&aside, id, origin, orders);
                }
            }
        }
    }
}

/// How long a button says that it copied.
const COPIED: f64 = 1.5;

pub(super) fn tool(
    ui: &Ui,
    set: &Setter,
    id: Id,
    center: Pos2,
    (icon, name): (char, &str),
    act: &Act,
    orders: &mut Vec<Order>,
) {
    let pressed = press(ui, id, Rect::from_center_size(center, TOOL), name, Look::Bare, set.theme);
    let now = ui.input(|input| input.time);
    match act {
        Act::Does(order) if pressed.clicked() => {
            if matches!(order, Order::Copy(_)) {
                ui.data_mut(|data| data.insert_temp(id, now));
                ui.ctx().request_repaint_after_secs(COPIED as f32);
            }
            orders.push(order.clone());
        }
        Act::Does(_) => {}
        Act::Offers(ways) => menu::under(&pressed, |ui| {
            let chosen = ways.iter().filter(|(mark, name, _)| menu::item(ui, set, *mark, name));
            orders.extend(chosen.map(|(.., order)| order.clone()));
        }),
        Act::Tells if pressed.has_focus() => pressed.show_tooltip_text(name),
        Act::Tells => {}
    }
    let copied = ui.data(|data| data.get_temp::<f64>(id)).is_some_and(|since| now - since < COPIED);
    let (icon, name) = if copied { (theme::icon::CHECK, set.words.say(IS_COPIED)) } else { (icon, name) };
    let ink = if pressed.hovered() { set.theme.foreground } else { set.theme.suggestion };
    let mark = set.icon(icon, 14.0, ink);
    ui.painter().galley(center - mark.size() / 2.0, mark, ink);
    pressed.on_hover_text(name);
}
