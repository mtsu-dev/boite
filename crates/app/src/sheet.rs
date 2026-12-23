//! What has been laid out and where: kept while it does not change, so that drawing it again costs nothing but the
//! drawing. A sheet is made by a [`Setter`] and placed in others.

use crate::{
    app::Order,
    logo, menu,
    order::State,
    pictures::Picture,
    portraits::Portrait,
    state,
    texts::Text,
    theme::{self, Face, RADIUS_MD, TEXT_META, Theme},
    words::Words,
};
use api::Time;
use egui::{
    Align2, Color32, Context, CornerRadius, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect, Response, Role, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    text_selection::LabelSelectionState,
    vec2,
};
use std::{sync::Arc, time::Duration};

const IS_COPIED: Text = Text("Copied", "Copié");

#[derive(Clone, Default)]
pub struct Sheet {
    pieces: Vec<Piece>,
    pub size: Vec2,
}

#[derive(Clone)]
enum Piece {
    Fill {
        rect: Rect,
        corners: CornerRadius,
        fill: Color32,
        edge: Color32,
    },
    /// Words a person can select and copy.
    Text {
        at: Pos2,
        galley: Arc<Galley>,
    },
    /// An icon, or the name of a button.
    Mark {
        at: Pos2,
        galley: Arc<Galley>,
    },
    Press {
        rect: Rect,
        name: String,
        look: Look,
        order: Order,
    },
    /// A small button that is an icon.
    Tool {
        center: Pos2,
        icon: char,
        name: String,
        act: Act,
        words: &'static Words,
    },
    /// Who speaks: an agent by its mark, a mochi by its face.
    Sign {
        at: Pos2,
        sign: Sign,
    },
    /// Whole in its place, or all over it.
    Picture {
        rect: Rect,
        picture: Picture,
        corners: CornerRadius,
        fills: bool,
    },
    /// How long something has gone on, up to this second, and an arc after it when it `turns`.
    Clock {
        anchor: Align2,
        at: Pos2,
        since: Time,
        ink: Color32,
        words: &'static Words,
        turns: bool,
    },
    /// Something at work.
    Spin {
        at: Pos2,
    },
    /// What shows only while the pointer is over a place, or the keyboard in it.
    Aside {
        over: Rect,
        sheet: Sheet,
    },
}

/// What a small button does.
#[derive(Clone)]
pub enum Act {
    Does(Order),
    /// Asks which of these.
    Offers(Vec<(char, &'static str, Order)>),
    /// Only says its name, which holds what there is to know.
    Tells,
}

#[derive(Clone)]
pub enum Sign {
    /// What identifies the agent, then its name.
    Agent(String, String),
    Mochi(Portrait),
    /// How a conversation stands.
    State(State),
}

/// How a thing that is pressed looks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A button whose ground is drawn by who asks for it.
    Drawn,
    /// Nothing until the pointer is over it.
    Bare,
    /// A link: only the pointer's shape tells.
    Link,
    Outline,
    Primary,
}

/// What laying out needs to know.
#[derive(Clone, Copy)]
pub struct Setter<'a> {
    pub ctx: &'a Context,
    pub theme: &'static Theme,
    pub words: &'static Words,
}

impl Setter<'_> {
    pub fn job(&self, job: LayoutJob) -> Arc<Galley> {
        self.ctx.fonts_mut(|fonts| fonts.layout_job(job))
    }

    pub fn text(&self, text: impl Into<String>, format: TextFormat, width: f32) -> Arc<Galley> {
        let mut job = LayoutJob::single_section(text.into(), format);
        job.wrap = TextWrapping::wrap_at_width(width);
        self.job(job)
    }

    /// One line, cut where the room ends.
    pub fn line(&self, text: impl Into<String>, format: TextFormat, width: f32) -> Arc<Galley> {
        let mut job = LayoutJob::single_section(text.into(), format);
        job.wrap = TextWrapping::truncate_at_width(width);
        self.job(job)
    }

    pub fn icon(&self, icon: char, size: f32, color: Color32) -> Arc<Galley> {
        self.text(icon, Theme::text(Face::Icon, size, color), f32::INFINITY)
    }
}

impl Sheet {
    pub fn fill(&mut self, rect: Rect, corners: impl Into<CornerRadius>, fill: Color32, edge: Color32) {
        self.pieces.push(Piece::Fill { rect, corners: corners.into(), fill, edge });
        self.reach(rect.max);
    }

    pub fn text(&mut self, at: Pos2, galley: Arc<Galley>) {
        self.reach(at + galley.size());
        self.pieces.push(Piece::Text { at, galley });
    }

    pub fn mark(&mut self, anchor: Align2, at: Pos2, galley: Arc<Galley>) {
        let rect = anchor.anchor_size(at, galley.size());
        self.reach(rect.max);
        self.pieces.push(Piece::Mark { at: rect.min, galley });
    }

    pub fn press(&mut self, rect: Rect, name: impl Into<String>, look: Look, order: Order) {
        self.pieces.push(Piece::Press { rect, name: name.into(), look, order });
        self.reach(rect.max);
    }

    /// A button named by its words, whose right end is at `right`. Returns its left one.
    pub fn button(&mut self, set: &Setter, right: f32, middle: f32, name: &str, look: Look, order: Order) -> f32 {
        let ink = if look == Look::Primary { set.theme.accent_ink } else { set.theme.muted };
        let galley = set.line(name, Theme::text(Face::Text, 14.0, ink), f32::INFINITY);
        let size = vec2(galley.size().x + 26.0, 30.0);
        let rect = Rect::from_min_size(pos2(right - size.x, middle - 15.0), size);
        self.press(rect, name, look, order);
        self.mark(Align2::CENTER_CENTER, rect.center(), galley);
        rect.left()
    }

    pub fn clock(&mut self, set: &Setter, anchor: Align2, at: Pos2, since: Time, turns: bool) {
        self.pieces.push(Piece::Clock { anchor, at, since, ink: set.theme.muted, words: set.words, turns });
        self.reach(at);
    }

    pub fn spin(&mut self, at: Pos2) {
        self.pieces.push(Piece::Spin { at });
        self.reach(at);
    }

    /// Puts another sheet in this one.
    pub fn place(&mut self, sheet: &Self, by: Vec2) {
        self.pieces.extend(sheet.pieces.iter().cloned().map(|mut piece| {
            match &mut piece {
                Piece::Fill { rect, .. } | Piece::Press { rect, .. } | Piece::Picture { rect, .. } => {
                    *rect = rect.translate(by)
                }
                Piece::Text { at, .. }
                | Piece::Mark { at, .. }
                | Piece::Clock { at, .. }
                | Piece::Spin { at }
                | Piece::Sign { at, .. }
                | Piece::Tool { center: at, .. } => *at += by,
                Piece::Aside { over, sheet } => {
                    let mut moved = Self::default();
                    moved.place(sheet, by);
                    (*over, *sheet) = (over.translate(by), moved);
                }
            }
            piece
        }));
        self.reach((by + sheet.size).to_pos2());
    }

    /// Another sheet that shows while the pointer is over a place of this one. Its own room is always kept.
    pub fn aside(&mut self, over: Rect, sheet: Self) {
        self.reach(sheet.size.to_pos2());
        self.pieces.push(Piece::Aside { over, sheet });
    }

    pub fn picture(&mut self, rect: Rect, picture: Picture, corners: impl Into<CornerRadius>, fills: bool) {
        self.pieces.push(Piece::Picture { rect, picture, corners: corners.into(), fills });
        self.reach(rect.max);
    }

    /// A small button that is an icon, around there.
    pub fn tool(&mut self, set: &Setter, center: Pos2, icon: char, name: impl Into<String>, act: Act) {
        self.pieces.push(Piece::Tool { center, icon, name: name.into(), act, words: set.words });
        self.reach(center + TOOL / 2.0);
    }

    pub fn sign(&mut self, at: Pos2, sign: Sign) {
        self.pieces.push(Piece::Sign { at, sign });
        self.reach(at);
    }

    fn reach(&mut self, to: Pos2) {
        self.size = self.size.max(to.to_vec2());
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

const TOOL: Vec2 = vec2(28.0, 24.0);
/// How long a button says that it copied.
const COPIED: f64 = 1.5;

fn tool(ui: &Ui, set: &Setter, id: Id, center: Pos2, (icon, name): (char, &str), act: &Act, orders: &mut Vec<Order>) {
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

/// A place of the same layer that is hidden or cut apart from the rest.
pub fn part(ui: &Ui, id: Id, shown: Rect) -> Ui {
    let mut part = Ui::new(ui.ctx().clone(), id, UiBuilder::new().layer_id(ui.layer_id()).max_rect(shown));
    part.set_clip_rect(ui.clip_rect().intersect(shown));
    part
}

/// The ground of something that is pressed, with its name for who cannot see it.
pub fn press(ui: &Ui, id: Id, rect: Rect, name: &str, look: Look, theme: &Theme) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        let kind = if look == Look::Link { Role::Link } else { Role::Button };
        WidgetInfo::labeled(kind, ui.is_enabled(), name)
    });
    let corners = CornerRadius::same(RADIUS_MD);
    match look {
        Look::Link | Look::Bare | Look::Drawn => {}
        Look::Outline => {
            ui.painter().rect(rect, corners, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
        }
        Look::Primary => drop(ui.painter().rect_filled(rect, corners, theme.accent)),
    }
    if response.hovered() {
        ui.set_cursor_icon(CursorIcon::PointingHand);
        if !matches!(look, Look::Link | Look::Drawn) {
            let over = if response.is_pointer_button_down_on() { theme.active } else { theme.hover };
            ui.painter().rect_filled(rect, corners, over);
        }
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, corners, Stroke::new(2.0, theme.accent), StrokeKind::Outside);
    }
    response
}

/// A button that is only an icon.
pub fn icon_button(ui: &Ui, set: &Setter, center: Pos2, icon: char, size: f32, name: &str, on: bool) -> bool {
    let ink = if on { set.theme.muted } else { set.theme.faint };
    let galley = set.icon(icon, size, ink);
    let rect = Rect::from_center_size(center, Vec2::splat(theme::CONTROL_HEAD));
    let pressed =
        on && press(ui, ui.scope_id().with(name), rect, name, Look::Bare, set.theme).on_hover_text(name).clicked();
    ui.painter().galley(center - galley.size() / 2.0, galley, ink);
    pressed
}

/// The room a text takes: all of the width once it wraps, as in a browser.
pub fn extent(galley: &Galley, width: f32) -> Vec2 {
    let wraps = galley.rows.split_last().is_some_and(|(_, rows)| rows.iter().any(|row| !row.ends_with_newline));
    Vec2::new(if wraps { width } else { galley.size().x }, galley.size().y)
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
