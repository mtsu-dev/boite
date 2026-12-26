//! A sheet on the screen: what is painted, and what can be pressed.

use super::{Act, Look, Piece, Setter, Sheet, Sign, TOOL, part, press};
use crate::{
    app::Order,
    logo,
    markdown::Target,
    menu,
    shown::sound,
    state,
    texts::Text,
    theme::{self, Face, TEXT_META, Theme},
    words::Words,
};
use api::Time;
use egui::{
    Color32, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, text_selection::LabelSelectionState, vec2,
};
use std::{sync::Arc, time::Duration};

pub const IS_COPIED: Text = Text("Copied", "Copié");

impl Sheet {
    pub fn told(&mut self, rect: Rect, name: impl Into<String>, tells: bool) {
        self.pieces.push(Piece::Told { rect, name: name.into(), tells });
    }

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
                Piece::Code { at, code } => {
                    painter.galley(*at + by, code.plain.clone(), Color32::PLACEHOLDER);
                }
                Piece::Shape(shape) => drop(painter.add(moved(shape, by))),
                Piece::Part { at, sheet } => sheet.paint(painter, *at + by),
                Piece::Press { .. }
                | Piece::Link { .. }
                | Piece::Sound { .. }
                | Piece::Told { .. }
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
        let theme = &Theme::of(ui.ctx());
        let by = origin.to_vec2();
        for (number, piece) in self.pieces.iter().enumerate() {
            match piece {
                Piece::Fill { rect, corners, fill, edge } => {
                    ui.painter().rect(rect.translate(by), *corners, *fill, Theme::hairline(*edge), StrokeKind::Inside);
                }
                Piece::Shape(shape) => drop(ui.painter().add(moved(shape, by))),
                Piece::Mark { at, galley } => {
                    ui.painter().galley(*at + by, galley.clone(), Color32::PLACEHOLDER);
                }
                Piece::Text { at, galley } => {
                    text(ui, id.with(number), *at + by, galley.clone());
                }
                Piece::Code { at, code } => {
                    let seen = ui.is_rect_visible(Rect::from_min_size(*at + by, code.plain.size()));
                    let galley = if seen { code.galley(ui.ctx()) } else { code.plain.clone() };
                    text(ui, id.with(number), *at + by, galley);
                }
                Piece::Press { rect, name, look, order, hint, about } => {
                    let id = about.map_or(id, |about| id.with(about)).with(number);
                    let pressed = press(ui, id, rect.translate(by), name, *look, theme);
                    if pressed.clicked() {
                        orders.push(order.clone());
                    }
                    if !hint.is_empty() {
                        pressed.on_hover_text(hint);
                    }
                }
                Piece::Link { rect, name, target, words } => {
                    let set = Setter { ctx: ui.ctx(), theme, words };
                    link(ui, &set, id.with(number), (rect.translate(by), name), target, orders);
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
                Piece::Sound { rect, of, name, words } => {
                    let set = Setter { ctx: ui.ctx(), theme, words };
                    sound::show(ui, &set, rect.translate(by), (*of, name), orders);
                }
                Piece::Spin { at } => spinner(ui, *at + by, 5.0, theme.accent_text),
                Piece::Told { rect, name, tells } => {
                    let said = ui.interact(rect.translate(by), id.with(number), Sense::hover());
                    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
                    if *tells {
                        said.on_hover_text(name);
                    }
                }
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
                Piece::Part { at, sheet } => {
                    let place = Rect::from_min_size(*at + by, sheet.size).expand(AROUND);
                    if ui.is_rect_visible(place) || selects(ui) {
                        sheet.draw(ui, id.with(number), *at + by, orders);
                    }
                }
            }
        }
    }
}

/// The turning arc of something at work.
pub fn spinner(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    let turn = (ui.input(|input| input.time) % 1.0) as f32 * std::f32::consts::TAU;
    let points = (0..=16).map(|step| center + radius * Vec2::angled(turn + step as f32 / 16.0 * 4.7)).collect();
    ui.painter().line(points, Stroke::new(1.5, color));
    // Fast enough to look alive, slow enough to be free.
    ui.ctx().request_repaint_after_secs(1.0 / 20.0);
}

/// Text of the size of times and counts.
pub fn meta(set: &Setter, text: impl Into<String>, color: Color32) -> Arc<Galley> {
    set.line(text, Theme::text(Face::Text, TEXT_META, color), f32::INFINITY)
}

/// How far what a part draws may reach out of its size.
const AROUND: f32 = 40.0;

/// Whether words are selected: egui forgets them as soon as one end of them is not drawn.
fn selects(ui: &Ui) -> bool {
    ui.ctx().with_plugin(|state: &mut LabelSelectionState| state.has_selection()).unwrap_or_default()
}

fn moved(shape: &Shape, by: Vec2) -> Shape {
    let mut shape = shape.clone();
    shape.translate(by);
    shape
}

/// Words that can be selected.
fn text(ui: &Ui, id: Id, at: Pos2, galley: Arc<Galley>) {
    let said = ui.interact(Rect::from_min_size(at, galley.size()), id, Sense::click_and_drag() - Sense::FOCUSABLE);
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text()));
    if said.hovered() {
        ui.set_cursor_icon(CursorIcon::Text);
    }
    LabelSelectionState::label_text_selection(ui, &said, at, galley, Color32::PLACEHOLDER, Stroke::NONE);
}

/// Words that lead somewhere: the second button of the pointer says what else can be done with that.
fn link(ui: &Ui, set: &Setter, id: Id, (rect, name): (Rect, &str), target: &Target, orders: &mut Vec<Order>) {
    let pressed = press(ui, id, rect, name, Look::Link, set.theme);
    if pressed.clicked() {
        orders.push(target.order());
    }
    menu::beside(ui, &pressed, |ui| {
        for (mark, name, order) in target.ways(set.words) {
            if menu::item(ui, set, mark, name) {
                orders.push(order);
            }
        }
    });
    if pressed.hovered() {
        let address = target.address();
        if address != name {
            pressed.on_hover_text(address);
        }
    }
}

/// How long a button says that it copied.
pub const COPIED: f64 = 1.5;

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
