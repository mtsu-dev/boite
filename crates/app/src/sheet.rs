//! What has been laid out and where: kept while it does not change, so that drawing it again costs nothing but the
//! drawing. A sheet is made by a [`Setter`] and placed in others.

use crate::{
    app::Order,
    theme::{Face, RADIUS_MD, TEXT_META, Theme},
    words::Words,
};
use egui::{
    Align2, Color32, Context, CornerRadius, CursorIcon, Galley, Id, Pos2, Rect, Response, Role, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    text_selection::LabelSelectionState,
    vec2,
};
use std::sync::Arc;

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

    /// Puts another sheet in this one.
    pub fn place(&mut self, sheet: &Self, by: Vec2) {
        self.pieces.extend(sheet.pieces.iter().cloned().map(|mut piece| {
            match &mut piece {
                Piece::Fill { rect, .. } | Piece::Press { rect, .. } => *rect = rect.translate(by),
                Piece::Text { at, .. } | Piece::Mark { at, .. } => *at += by,
            }
            piece
        }));
        self.reach((by + sheet.size).to_pos2());
    }

    fn reach(&mut self, to: Pos2) {
        self.size = self.size.max(to.to_vec2());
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
            }
        }
    }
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
    let rect = Rect::from_center_size(center, Vec2::splat(crate::theme::CONTROL_HEAD));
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
