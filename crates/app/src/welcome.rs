//! The tour that a person sees once, the first time they open the window on this machine, and again from the search: six
//! steps in a card beside the conversation, which goes on. Each step has the switches of what it explains.

pub mod ask;
pub mod first;
mod found;
mod scenes;
mod steps;
mod voice;

use crate::{
    app::{Order, View},
    form::{self, Written},
    phone,
    sheet::{Look, Setter, icon_button, meta, part, press},
    texts::{RETURN, Text},
    theme::{FRAME_GAP, Face, RADIUS_LG, TEXT_BODY, TEXT_TITLE, Theme, icon},
};
use egui::{
    Area, Color32, Context, Id, Key, Modifiers, Order as Layer, PointerButton, Pos2, Rect, Role, Sense, Stroke,
    StrokeKind, TextFormat, Ui, WidgetInfo, pos2, vec2,
};
use steps::{PHONE, STEPS, Step};

/// The version of the tour, kept once it is closed.
pub const TOUR: u32 = 8;

pub const LABEL: Text = Text("Getting started", "Prise en main");
const SHUT: Text = Text("Close the tour", "Fermer la prise en main");
const NEXT: Text = Text("Next", "Suivant");
const LAST: Text = Text("Let's Boite", "À moi de boiter");
const GO: Text = Text("Go to step {}", "Aller à l'étape {}");

const HEAD: f32 = 48.0;
const FOOT: f32 = 53.0;
/// A window that is narrower has the tour over the conversation, and not beside it.
const NARROW: f32 = 900.0;

#[derive(Default)]
pub struct Welcome {
    step: usize,
    /// The part of the step about the conversation.
    part: usize,
    written: Written,
    /// The person asked for it: it takes the keyboard, once.
    called: bool,
    /// What had the keyboard then, and has it again after.
    before: Option<Id>,
    /// The keyboard was in it in the last frame, and it is told to go.
    inside: bool,
    pub leaves: bool,
    /// The person asked for a model to dictate with, once the core listens with one.
    gets: bool,
    /// When the core was last asked how the voice is.
    asked: f64,
}

/// Where it stands, which `page` makes room for.
pub fn place(whole: Rect, page: &mut Rect) -> Rect {
    if whole.width() < NARROW {
        let place = page.with_max_y(page.top() + (page.height() * 0.58).min(560.0));
        page.min.y = place.bottom() + FRAME_GAP;
        return place;
    }
    let place = page.with_min_x(page.right() - (whole.width() * 0.32).clamp(340.0, 440.0));
    page.max.x = place.left() - FRAME_GAP;
    place
}

/// The steps that it has here.
fn steps(ctx: &Context) -> &'static [Step] {
    if phone::is_on(ctx) { &PHONE } else { &STEPS }
}

fn title() -> Id {
    Id::unique("tour title")
}

fn onward() -> Id {
    Id::unique("tour onward")
}

/// Where the keyboard lands in it.
pub fn landing() -> Id {
    onward()
}

impl Welcome {
    /// One that a person asked for, from there.
    pub fn called(before: Option<Id>) -> Self {
        Self { called: true, before, ..Self::default() }
    }

    /// Escape closes it from inside. Elsewhere the key is for what is there.
    pub fn keys(&mut self, ui: &Ui) {
        self.leaves |= self.inside && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    }

    /// On a phone it hangs over the head of what is there, and leaves the box where a person writes. Says whether it stays.
    pub fn over(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        let all = ui.ctx().content_rect().shrink(8.0);
        let place = all.with_max_y(all.top() + (ui.ctx().content_rect().height() * 0.58).min(560.0));
        let area = Area::new(Id::unique("tour")).order(Layer::Middle).fixed_pos(place.min).constrain(false);
        let shown = area.show(ui.ctx(), |ui| {
            ui.allocate_rect(place, Sense::click());
            self.show(ui, view, place, orders)
        });
        shown.inner
    }

    /// Says whether it stays.
    pub fn show(&mut self, ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) -> bool {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let steps = steps(ui.ctx());
        self.step = self.step.min(steps.len() - 1);
        ui.painter().add(theme.shadow().as_shape(place, RADIUS_LG));
        ui.painter().rect(place, RADIUS_LG, theme.overlay(), Theme::hairline(theme.over_edge()), StrokeKind::Inside);
        let head = place.with_max_y(place.top() + HEAD);
        let label = meta(set, words.say(LABEL), theme.muted);
        mark(ui, head.left_center() + vec2(26.0, 0.0), theme.muted);
        ui.painter().galley(pos2(head.left() + 43.0, head.center().y - label.size().y / 2.0), label, theme.muted);
        let shut =
            icon_button(ui, set, head.right_center() - vec2(28.0, 0.0), icon::CLOSE, 16.0, words.say(SHUT), true);
        let foot = place.with_min_y(place.bottom() - FOOT);
        let screen = Rect::from_min_max(
            pos2(place.left(), head.bottom() - if phone::is_on(ui.ctx()) { 0.0 } else { 25.0 }),
            pos2(place.right(), foot.top()),
        );
        let mut written = std::mem::take(&mut self.written);
        form::page(ui, *view, (screen, f32::INFINITY, ("tour", self.step)), (&mut written, orders), |form| {
            let said = set.text(
                words.say(steps[self.step].0),
                TextFormat { line_height: Some(27.0), ..Theme::text(Face::Title, TEXT_TITLE + 4.0, theme.foreground) },
                form.ui.available_width(),
            );
            let line =
                form.ui.allocate_exact_size(vec2(form.ui.available_width(), said.size().y + 6.0), Sense::hover()).0;
            let held = form.ui.interact(line, title(), Sense::focusable_noninteractive());
            held.widget_info(|| WidgetInfo::labeled(Role::Heading, true, words.say(steps[self.step].0)));
            form.ui.painter().galley(line.min, said, theme.foreground);
            steps[self.step].1(self, form);
        });
        self.written = written;
        let done = self.foot(ui, set, foot);
        let held = ui.memory(egui::Memory::focused).and_then(|id| ui.ctx().read_response(id));
        self.inside = held.is_some_and(|held| place.contains(held.rect.center()));
        if std::mem::take(&mut self.called) {
            ui.memory_mut(|memory| memory.request_focus(onward()));
        }
        let stays = !(shut || done || self.leaves);
        if !stays && (self.inside || self.leaves) {
            let back = self.before.unwrap_or_else(crate::composer::field);
            ui.memory_mut(|memory| memory.request_focus(back));
        }
        stays
    }

    /// The way through the steps. Says whether the last one was left.
    fn foot(&mut self, ui: &mut Ui, set: &Setter, place: Rect) -> bool {
        let (theme, words, middle, steps) = (set.theme, set.words, place.center().y, steps(ui.ctx()));
        ui.painter().hline(place.shrink2(vec2(1.0, 0.0)).x_range(), place.top(), Theme::hairline(theme.border));
        let mut to = None;
        for (nth, (name, _)) in steps.iter().enumerate() {
            let on = nth == self.step;
            let dot =
                Rect::from_min_size(pos2(place.left() + 12.0 + 22.0 * nth as f32, middle - 16.0), vec2(22.0, 32.0));
            let name = format!("{}: {}", words.fill(GO, nth + 1), words.say(*name));
            let pressed = press(ui, Id::unique("tour dot").with(nth), dot, &name, Look::Drawn, theme);
            pressed.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
            let size = vec2(if on { 14.0 } else { 6.0 }, 6.0);
            let lit = on || pressed.hovered();
            let ink = if lit { theme.foreground } else { theme.edge };
            ui.painter().rect_filled(Rect::from_center_size(dot.center(), size), 3, ink);
            if pressed.on_hover_text(name).clicked() {
                to = Some(nth);
            }
        }
        // The second press of a double click means the same: one step, and never two.
        let twice = ui.input(|input| input.pointer.button_double_clicked(PointerButton::Primary));
        let mut right = place.right() - 16.0;
        let mut button = |id: Id, text: Text, look: Look, can: bool| {
            let ink = if look == Look::Primary { theme.accent_ink } else { theme.muted };
            let said = set.line(words.say(text), Theme::text(Face::Medium, TEXT_BODY, ink), f32::INFINITY);
            let size = vec2(said.size().x + 28.0, if phone::is_on(ui.ctx()) { 40.0 } else { 32.0 });
            let at = Rect::from_min_size(pos2(right - size.x, middle - size.y / 2.0), size);
            right = at.left() - 8.0;
            let mut part = part(ui, id.with("part"), at.expand(4.0));
            if !can {
                part.disable();
            }
            let pressed = press(&part, id, at, words.say(text), look, theme);
            part.painter().galley(at.center() - said.size() / 2.0, said, ink);
            pressed.clicked() && !twice
        };
        let is_last = self.step + 1 == steps.len();
        let onward = button(onward(), if is_last { LAST } else { NEXT }, Look::Primary, true);
        if button(Id::unique("tour return"), RETURN, Look::Bare, self.step > 0) {
            to = Some(self.step - 1);
        }
        if onward && !is_last {
            to = Some(self.step + 1);
        }
        if let Some(to) = to {
            self.step = to;
            ui.memory_mut(|memory| memory.request_focus(title()));
        }
        onward && is_last
    }
}

/// The sign of the app, 18 points high: a shelf of two levels, with a small box on one and a larger one under it.
fn mark(ui: &Ui, center: Pos2, ink: Color32) {
    let place = |left: f32, top: f32, wide: f32, tall: f32| {
        Rect::from_min_size(center + vec2(left - 12.0, top - 12.0) * 0.75, vec2(wide, tall) * 0.75)
    };
    let (line, shelf) = (Stroke::new(1.3, ink), place(4.0, 3.0, 16.0, 18.0));
    ui.painter().rect_stroke(shelf, 1, line, StrokeKind::Middle);
    ui.painter().hline(shelf.x_range(), place(4.0, 10.0, 0.0, 0.0).top(), line);
    ui.painter().rect_filled(place(5.75, 4.75, 3.5, 3.5), 0, ink);
    ui.painter().rect_filled(place(5.75, 12.25, 6.5, 6.5), 0, ink);
}

/// The letters of a paragraph.
fn letters(ink: Color32) -> TextFormat {
    TextFormat { line_height: Some(TEXT_BODY * 1.6), ..Theme::text(Face::Text, TEXT_BODY, ink) }
}

/// A paragraph of a step.
fn lead(form: &mut form::Form, text: &str) {
    let (set, ink) = (form.view.set, form.view.set.theme.muted);
    let said = set.text(text, letters(ink), form.ui.available_width());
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), said.size().y), Sense::hover()).0;
    form.read(place.min, said, ink);
}

/// The same for what is said on the side.
fn detail(form: &mut form::Form, text: &str) {
    form.ui.add_space(6.0);
    lead(form, text);
}
