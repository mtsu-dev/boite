//! What a page beside the conversations is made of: a title over a card, lines with a control
//! at their end, and what a person writes in them.

mod button;
mod cells;
mod field;
mod frame;
mod hand;
mod next;
mod pick;
mod says;
mod sends;
mod stay;
mod tile;

pub use button::{button, button_wide, sure_button, sure_sign, sure_sign_wide, sure_wide, switch, track, tracked};
pub use field::{Field, Written, named};
pub use hand::{hand, keep};
pub use sends::Sent;
pub use tile::Tile;

use crate::{
    app::{Order, Seat, View},
    lit::{self, Ends},
    logo, phone,
    sheet::{Look, press, spinner},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, TEXT_META, Theme, icon},
};
use egui::{
    AsIdSalt, Color32, Context, Id, Painter, Pos2, Rect, Response, Role, Sense, Shape, StrokeKind, TextFormat, Ui,
    UiBuilder, WidgetInfo, epaint::RectShape, pos2, text_edit::TextEditState, vec2,
};
use std::mem;

/// The column of a page, and the room beside it that a narrow window leaves.
pub const WIDE: f32 = 920.0;
const GUTTER: f32 = 32.0;
pub const PAD: f32 = 20.0;
pub const LINE: f32 = 64.0;
/// Over the first line of a card and under its last.
const AIR: f32 = 4.0;
/// Between the name of a line and what is under it: on a page, then in a small card.
const UNDER: [f32; 2] = [4.75, 2.0];
pub const CONTROL: f32 = 36.0;
/// The words of a line have this much room on a phone, or its control is under them.
const LEAST: f32 = 150.0;
/// Around the word that says which builds have something.
const STAGE: f32 = 9.0;
/// The size of what names a line.
pub const TEXT_HEAD: f32 = 15.0;

/// A small drawing around a place, of the nth of a few, in this ink.
pub type Signs = fn(&Painter, Pos2, usize, Color32);

pub struct Form<'a> {
    pub ui: &'a mut Ui,
    pub view: View<'a>,
    pub written: &'a mut Written,
    pub orders: &'a mut Vec<Order>,
    /// The next line begins its card: nothing parts it from what is above.
    first: bool,
    /// Draws what stands before the name of each choice of the next line, by its place among them.
    signs: Option<(Signs, f32)>,
    /// The choice that the pointer or the keyboard is on, in the line that was drawn last.
    pub pointed: Option<usize>,
    /// What the `i` of the next title or line says.
    tip: Vec<(&'static str, &'static str)>,
    /// What the button at the end of the next title is called, and what it asks once more.
    again: Option<(&'static str, Order)>,
    /// The sign before the name of the next line.
    sign: Option<char>,
    /// The word in a frame after the name of the next line.
    stage: Option<&'static str>,
    /// The title of the card that a person came for, until it is in view.
    pub goal: Option<&'static str>,
    /// Why the next line is not the person's to change.
    lock: Option<String>,
    /// The next line can only be read: what it sets does nothing on this machine.
    pub idle: bool,
    /// In a small card, whose lines take less room than those of a page.
    small: bool,
    /// What comes next is right under the title of the page.
    titled: bool,
    /// A mark after the next title says that what is under it moves by itself.
    lives: bool,
    /// The next cells are in a card: a line is around each, and not a ground.
    framed: bool,
}

/// How far out of sight a line is drawn.
const NEAR: f32 = 300.0;

/// A page that scrolls in its place, in a column of this width at most.
pub fn page(
    ui: &mut Ui,
    view: View,
    place: (Rect, f32, impl AsIdSalt),
    kept: (&mut Written, &mut Vec<Order>),
    inside: impl FnOnce(&mut Form),
) {
    page_from(ui, view, place, f32::INFINITY, kept, inside);
}

/// The same with its column no further than this from the left of its place, where [`page`] has it in the middle.
pub fn page_from(
    ui: &mut Ui,
    view: View,
    (place, wide, id): (Rect, f32, impl AsIdSalt),
    most: f32,
    (written, orders): (&mut Written, &mut Vec<Order>),
    inside: impl FnOnce(&mut Form),
) {
    let place = place.shrink(1.0);
    ui.scope_builder(UiBuilder::new().max_rect(place).id_salt("page"), |ui| {
        ui.shrink_clip_rect(place);
        stay::scroll(ui, id, |ui| {
            let page = ui.scope_id();
            // What fills its place stands as near its edge as the title over it.
            let gutter = if phone::is_on(ui.ctx()) { phone::AIR } else { GUTTER };
            let width = wide.min(place.width() - 2.0 * if wide.is_finite() { gutter } else { PAD });
            let mut column = ui.available_rect_before_wrap();
            column.min.x = place.left() + most.min((place.width() - width) / 2.0);
            column.max.x = column.min.x + width;
            ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.add_space(gutter);
                let own = lit::Page { id: Id::unique("page"), shown: place, item: None };
                let ctx = ui.ctx().clone();
                lit::page(&ctx, own, || inside(&mut Form::new(ui, view, (written, orders), true)));
                ui.add_space(GUTTER);
                follow(ui, page, place.height());
            });
        });
    });
}

/// Whether the dialog that a page is in comes in this frame.
fn coming() -> Id {
    Id::unique("a dialog that comes")
}

/// Has the pages that are drawn `inside` begin at their top: a button that has the keyboard from the start moves none.
pub fn afresh<T>(ctx: &Context, id: Id, inside: impl FnOnce() -> T) -> T {
    stay::begin(ctx, id);
    ctx.data_mut(|data| data.insert_temp(coming(), true));
    let shown = inside();
    ctx.data_mut(|data| data.remove::<bool>(coming()));
    shown
}

/// Tab can lead to what is out of sight, and the keyboard of a phone can cover it: the page goes there, once. Another
/// page may stand beside this one.
fn follow(ui: &Ui, page: Id, tall: f32) {
    let (held, last) = (stay::held(ui), Id::unique(("followed", page)));
    let now = held.map(|held| (held.0, tall));
    let before = ui.data_mut(|data| mem::replace(data.get_temp_mut_or_default::<Option<(Id, f32)>>(last), now));
    let is_coming = ui.data(|data| data.get_temp::<bool>(coming())).is_some();
    if let (Some((_, rect)), Some((focused, tall))) = (held, now)
        && (!is_coming || TextEditState::load(ui.ctx(), focused).is_some())
        && before.is_none_or(|before| before.0 != focused || before.1 > tall)
        && !ui.clip_rect().contains_rect(rect)
    {
        ui.scroll_to_rect(rect.expand(24.0), None);
    }
}

/// The ground of a card: a step over the page, with no line around it.
fn card(theme: &Theme, place: Rect) -> RectShape {
    // White is what stands out on a light page.
    let fill = if theme.is_dark() { theme.card } else { theme.surface_2 };
    RectShape::filled(place, RADIUS_LG, fill)
}

impl<'a> Form<'a> {
    fn new(
        ui: &'a mut Ui,
        view: View<'a>,
        (written, orders): (&'a mut Written, &'a mut Vec<Order>),
        first: bool,
    ) -> Self {
        Self {
            ui,
            view,
            written,
            orders,
            first,
            signs: None,
            pointed: None,
            tip: Vec::new(),
            again: None,
            sign: None,
            stage: None,
            goal: None,
            lock: None,
            idle: false,
            small: false,
            titled: false,
            lives: false,
            framed: false,
        }
    }

    /// Whether a line is in sight, or so close that Tab may come to it next: one that is not drawn has no focus.
    pub fn is_near(&self, line: Rect) -> bool {
        self.ui.is_rect_visible(line.expand(NEAR))
    }

    /// The title of the page, and beside it where what it sets applies: a button when that `picks` another place.
    pub fn title(&mut self, title: &str, (sign, scope): (char, &str), picks: bool) -> Option<Response> {
        let (set, theme) = (self.view.set, self.view.set.theme);
        // Large letters stand closer, and so do their lines.
        let format = Theme::text(Face::Title, 28.0, theme.foreground);
        let format = TextFormat { line_height: Some(28.0 * 1.2), extra_letter_spacing: 28.0 * -0.02, ..format };
        let said = set.text(title, format, self.ui.available_width());
        let after = said.size().x;
        let rect = self.words(said, 0.0);
        let after = after + self.tip(pos2(rect.left() + after, rect.center().y), title) + 12.0;
        let mut pressed = None;
        if !scope.is_empty() {
            let scope = set.line(scope, Theme::text(Face::Text, TEXT_META, theme.muted), rect.width() - after - 46.0);
            let sign = set.icon(sign, 14.0, theme.muted);
            let size = scope.size() + if picks { vec2(62.0, 10.0) } else { vec2(42.0, 4.75) };
            let chip = Rect::from_min_size(pos2(rect.left() + after, rect.center().y - size.y / 2.0), size);
            let id = self.ui.scope_id().with("scope");
            if picks {
                pressed = Some(press(self.ui, id, chip, scope.text(), Look::Outline, theme));
                let mark = set.icon(icon::CHEVRON_DOWN, 13.0, theme.muted);
                let at = pos2(chip.right() - 22.0, chip.center().y - mark.size().y / 2.0);
                self.ui.painter().galley(at, mark, theme.muted);
            } else {
                let edge = Theme::hairline(theme.border);
                self.ui.painter().rect_stroke(chip, size.y / 2.0, edge, StrokeKind::Inside);
                let said = self.ui.interact(chip, id, Sense::hover());
                said.widget_info(|| WidgetInfo::labeled(Role::Label, true, scope.text()));
            }
            let at = pos2(chip.left() + 11.0, chip.center().y - sign.size().y / 2.0);
            self.ui.painter().galley(at, sign, theme.muted);
            let at = pos2(chip.left() + 31.0, chip.center().y - scope.size().y / 2.0);
            self.ui.painter().galley(at, scope, theme.muted);
        }
        self.ui.add_space(16.0);
        self.titled = true;
        pressed
    }

    /// The title is over the page, and not on it.
    pub fn begins(&mut self) {
        self.titled = true;
    }

    /// Whether it is for a finger, on a window with room for this page alone.
    fn is_phone(&self) -> bool {
        phone::is_on(self.ui.ctx())
    }

    /// Puts a text on the page, that far from its edge. A person can select it.
    fn words(&mut self, galley: std::sync::Arc<egui::Galley>, inset: f32) -> Rect {
        let rect = self.ui.allocate_exact_size(vec2(self.ui.available_width(), galley.size().y), Sense::hover()).0;
        let place = Rect::from_min_size(rect.min + vec2(inset, 0.0), galley.size());
        lit::text(self.ui, self.ui.next_auto_id(), place.min, (galley, Ends::Line), rect.right());
        self.ui.skip_ahead_auto_ids(1);
        rect
    }

    /// A card and its title, with the lines that `inside` puts in it.
    pub fn card(&mut self, title: &str, inside: impl FnOnce(&mut Form)) {
        let set = self.view.set;
        if !title.is_empty() {
            self.head(title);
        }
        let ground = self.ui.painter().add(Shape::Noop);
        let (top, width) = (self.ui.cursor().min, self.ui.available_width());
        self.titled = false;
        let Self { ui, view, written, orders, .. } = self;
        ui.add_space(AIR);
        inside(&mut Form::new(ui, *view, (written, orders), true));
        ui.add_space(AIR);
        let rect = Rect::from_min_max(top, pos2(top.x + width, self.ui.cursor().top()));
        self.ui.painter().set(ground, card(set.theme, rect));
        self.ui.add_space(24.0);
    }

    /// The room of a line this tall, and what parts it from the one above.
    pub fn room(&mut self, tall: f32) -> Rect {
        // What parts two lines has a point of its own.
        let above = if mem::replace(&mut self.first, false) { 0.0 } else { 1.0 };
        let rect = self.ui.allocate_exact_size(vec2(self.ui.available_width(), tall + above), Sense::hover()).0;
        if above > 0.0 {
            let line = rect.shrink2(vec2(PAD, 0.0)).x_range();
            self.ui.painter().hline(line, rect.top() + 0.5, Theme::hairline(self.view.set.theme.border));
        }
        rect.with_min_y(rect.top() + above).shrink2(vec2(PAD, 0.0))
    }

    /// The room of what goes on under the line above: nothing parts the two.
    pub fn more(&mut self, tall: f32) -> Rect {
        self.first = true;
        let rect = self.room(tall);
        self.first = false;
        rect
    }

    /// Room over the first line of a card, which stays the first.
    pub fn top(&mut self, tall: f32) -> Rect {
        let rect = self.more(tall);
        self.first = true;
        rect
    }

    /// How wide what is in a card is.
    pub fn wide(&self) -> f32 {
        self.ui.available_width() - 2.0 * PAD
    }

    /// Draws a sign before the name of each choice of the line that comes next.
    pub fn signs(&mut self, signs: Signs, wide: f32) {
        self.signs = Some((signs, wide));
    }

    /// A line: its name, what it is for under it, and the room of a control this wide at its end.
    pub fn line(&mut self, name: &str, about: &str, wide: f32) -> Rect {
        self.told(name, about, "", wide)
    }

    /// The same, with a few words under its name.
    pub fn told(&mut self, name: &str, about: &str, under: &str, wide: f32) -> Rect {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let locked = self.lock.is_some() | mem::take(&mut self.idle);
        let sign = self.sign.take().map(|sign| set.icon(sign, 18.0, theme.muted));
        let inset = if sign.is_some() { 30.0 } else { 0.0 };
        let gap = if self.ui.available_width() < 480.0 { 12.0 } else { 60.0 };
        let (face, size, least) =
            if self.small { (Face::Text, TEXT_BODY, 38.0) } else { (Face::Medium, TEXT_HEAD, LINE) };
        let format = Theme::text(Face::Medium, TEXT_META, theme.muted);
        let stage = self.stage.take().map(|stage| set.line(stage, format, f32::INFINITY));
        let staged = stage.as_ref().map_or(0.0, |stage| stage.size().x + 2.0 * STAGE + 8.0);
        let beside = self.wide() - self.tips() - staged - inset;
        // Where the words would have no room beside the control, it is under them.
        let short = || {
            let name = set.line(name, Theme::text(face, size, theme.foreground), f32::INFINITY);
            about.is_empty() && under.is_empty() && name.size().x <= beside - wide - gap
        };
        let is_under = self.is_phone() && wide > 100.0 && beside - wide - gap < LEAST && !short();
        let room = if is_under { beside } else { beside - wide - gap };
        let title = set.text(name, Theme::text(face, size, theme.foreground), room);
        let about = [about, under].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
        let under =
            (!about.is_empty()).then(|| set.text(&about, Theme::text(Face::Text, TEXT_META, theme.subtle), room));
        let apart = UNDER[self.small as usize];
        let tall = title.size().y + under.as_ref().map_or(0.0, |under| under.size().y + apart);
        let rect = self.room((tall + if self.small { 16.0 } else { 24.0 }).max(least));
        stay::mark(self.ui, ("line", name), rect.top());
        if let Some(sign) = sign {
            self.ui.painter().galley(rect.left_center() - vec2(0.0, sign.size().y / 2.0), sign, theme.muted);
        }
        let mut at = pos2(rect.left() + inset, rect.center().y - tall / 2.0);
        let end = at + vec2(title.size().x, title.size().y / 2.0);
        let tips = self.tip(end, name);
        if let Some(stage) = stage {
            let left = end.x + if tips > 0.0 { tips } else { 8.0 };
            let frame = Rect::from_min_size(pos2(left, end.y - 11.0), vec2(stage.size().x + 2.0 * STAGE, 22.0));
            let line = Theme::hairline(theme.border);
            self.ui.painter().rect_stroke(frame, RADIUS_SM, line, StrokeKind::Inside);
            self.read(frame.center() - stage.size() / 2.0, stage, theme.muted);
        }
        let words = under.map(|galley| (&*about, galley));
        let title = (!name.is_empty()).then_some((name, title));
        for (text, galley) in [title, words].into_iter().flatten() {
            let id = self.ui.scope_id().with(("line", name, text));
            let below = galley.size().y + apart;
            lit::text(self.ui, id, at, (galley, Ends::Line), at.x + room);
            at.y += below;
        }
        let under = is_under.then(|| self.more(CONTROL + 14.0));
        // The lock says why under the pointer, and what it holds can only be read. Its words are as clear as any.
        if locked {
            self.ui.disable();
        }
        if let Some(place) = under {
            return Rect::from_min_size(place.min, vec2(wide.min(place.width()), CONTROL));
        }
        Rect::from_min_max(pos2(rect.right() - wide, rect.top()), rect.max)
    }

    /// Controls side by side, on as many rows as they need.
    pub fn row(&mut self, inside: impl FnOnce(&mut Form)) {
        let Self { ui, view, written, orders, .. } = self;
        ui.horizontal_wrapped(|ui| inside(&mut Form::new(ui, *view, (written, orders), true)));
    }

    /// The same in a card, as far from its sides as its lines.
    pub fn inset(&mut self, inside: impl FnOnce(&mut Form)) {
        let Self { ui, view, written, orders, .. } = self;
        let place = ui.available_rect_before_wrap().shrink2(vec2(PAD, 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                inside(&mut Form::new(ui, *view, (written, orders), true));
            });
        });
    }

    /// Lines of their own, that a person may change or only read. The id tells them from the same ones of another.
    pub fn part(&mut self, id: impl AsIdSalt, may: bool, inside: impl FnOnce(&mut Form)) {
        let Self { ui, view, written, orders, first, small, .. } = self;
        let first = mem::replace(first, false);
        let small = *small;
        ui.push_id(id, |ui| {
            ui.add_enabled_ui(may, |ui| {
                inside(&mut Form { small, ..Form::new(ui, *view, (written, orders), first) });
            });
        });
    }

    /// Lines of another machine: what they say is its own, and what is asked there goes to it.
    pub fn on(&mut self, seat: Seat, inside: impl FnOnce(&mut Form)) {
        let Self { ui, view, written, orders, first, .. } = self;
        let first = mem::replace(first, false);
        view.on(seat, orders, |view, orders| {
            ui.push_id(seat, |ui| inside(&mut Form::new(ui, *view, (written, orders), first)));
        });
    }

    /// A line whose end is a button.
    pub fn button(&mut self, name: &str, about: &str, does: &str, look: Look) -> bool {
        let wide = button_wide(self.view.set, does);
        let rect = self.line(name, about, wide);
        button(self.ui, self.view.set, rect, (name, does), look)
    }

    /// The same with a few words under its name.
    pub fn does(&mut self, name: &str, under: &str, does: &str) -> bool {
        let rect = self.told(name, "", under, button_wide(self.view.set, does));
        button(self.ui, self.view.set, rect, (name, does), Look::Bare)
    }

    /// The same for what cannot be taken back: the button asks once more before it does it.
    pub fn sure(&mut self, name: &str, does: &str) -> bool {
        let rect = self.line(name, "", sure_wide(self.ui, self.view.set, (name, does)));
        sure_button(self.ui, self.view.set, rect, (name, does))
    }

    /// A line that opens what is known of something, with the logo of its agent. Says whether it is open.
    pub fn fold(&mut self, provider: &str, name: &str, under: &str) -> bool {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let wide = self.ui.available_width() - 80.0;
        let small = Theme::text(Face::Text, TEXT_META, theme.subtle);
        // A phone has too little room for all of it in one line.
        let under = if self.is_phone() { set.text(under, small, wide) } else { set.line(under, small, wide) };
        let rect = self.room(LINE.max(under.size().y + 34.0));
        let open = self.opens(("fold", provider, name), rect, name);
        logo::show(self.ui, set, provider, name, rect.left_center() + vec2(12.0, 0.0), 24.0);
        let name = set.line(name, Theme::text(Face::Medium, TEXT_HEAD, theme.foreground), wide);
        let at = rect.left_center() + vec2(40.0, -(name.size().y + under.size().y) / 2.0);
        self.ui.painter().galley(at + vec2(0.0, name.size().y), under, theme.subtle);
        self.ui.painter().galley(at, name, theme.foreground);
        open
    }

    /// A line that opens the rest of a list. Says whether it is open.
    pub fn unfold(&mut self, name: &str) -> bool {
        self.unfold_as(name, name)
    }

    /// The same for a name that has a count, which does not say what it is.
    pub fn unfold_as(&mut self, what: &str, name: &str) -> bool {
        let set = self.view.set;
        let rect = self.room(CONTROL);
        let open = self.opens(("rest", what), rect, name);
        let name = set.line(name, Theme::text(Face::Text, TEXT_META, set.theme.muted), rect.width() - 40.0);
        self.ui.painter().galley(rect.left_center() - vec2(0.0, name.size().y / 2.0), name, set.theme.muted);
        open
    }

    /// A line that opens what belongs with it: its chevron stands before its name, and what is hidden peeks at its end.
    pub fn folds(&mut self, name: &str, peek: &str) -> bool {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let (rect, open) = self.folded(("rest", name), name);
        let peek = set.line(peek, Theme::text(Face::Text, TEXT_META, theme.subtle), rect.width() / 2.0);
        let room = rect.width() - peek.size().x - 12.0;
        let name = set.line(name, Theme::text(Face::Text, TEXT_META, theme.muted), room);
        self.ui.painter().galley(rect.left_center() - vec2(0.0, name.size().y / 2.0), name, theme.muted);
        let at = pos2(rect.right() - peek.size().x, rect.center().y - peek.size().y / 2.0);
        self.ui.painter().galley(at, peek, theme.subtle);
        open
    }

    /// The same with nothing drawn but its chevron. Gives the room after it, and whether it is open.
    pub fn folded(&mut self, id: impl std::hash::Hash + std::fmt::Debug, name: &str) -> (Rect, bool) {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let rect = self.room(CONTROL);
        let open = self.turns(id, rect, name);
        let chevron = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 14.0, theme.subtle);
        self.ui.painter().galley(rect.left_center() + vec2(4.0, -chevron.size().y / 2.0), chevron, theme.subtle);
        (Rect::from_min_max(pos2(rect.left() + 28.0, rect.top()), pos2(rect.right() - 4.0, rect.bottom())), open)
    }

    /// Has the rest of a list open until the person shuts it.
    pub fn begin_open(&self, name: &str) {
        let id = self.ui.scope_id().with(("rest", name));
        self.ui.data_mut(|data| *data.get_temp_mut_or(id, true));
    }

    /// A press on the whole line opens it or shuts it, and its chevron says which it is.
    fn opens(&mut self, id: impl std::hash::Hash + std::fmt::Debug, rect: Rect, name: &str) -> bool {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let open = self.turns(id, rect, name);
        let chevron = set.icon(if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 14.0, theme.muted);
        self.ui.painter().galley(rect.right_center() - vec2(20.0, chevron.size().y / 2.0), chevron, theme.muted);
        open
    }

    fn turns(&mut self, id: impl std::hash::Hash + std::fmt::Debug, rect: Rect, name: &str) -> bool {
        let theme = self.view.set.theme;
        let id = self.ui.scope_id().with(id);
        let open = self.ui.data(|data| data.get_temp::<bool>(id)).unwrap_or_default();
        let pressed = press(self.ui, id, rect.expand2(vec2(PAD - 1.0, -1.0)), name, Look::Bare, theme);
        self.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(open));
        if pressed.clicked() {
            self.ui.data_mut(|data| data.insert_temp(id, !open));
        }
        open
    }

    /// What was asked is not there yet.
    pub fn wait(&mut self) {
        let rect = self.room(LINE);
        spinner(self.ui, rect.center(), 6.0, self.view.set.theme.accent_text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, MouseWheelSource, MouseWheelUnit, RawInput, ScrollArea, TouchPhase};

    #[test]
    fn a_page_beside_another_stays_where_a_person_scrolls_it() {
        let ctx = Context::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 100.0));
        let mut at = 0.0;
        for nth in 0..60 {
            let mut events = vec![Event::PointerMoved(pos2(50.0, 50.0))];
            if nth == 10 {
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, -150.0),
                    phase: TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                    source: MouseWheelSource::Wheel,
                });
            }
            let time = Some(f64::from(nth) / 60.0);
            let output =
                ctx.run_ui(RawInput { screen_rect: Some(screen), time, events, ..RawInput::default() }, |ui| {
                    for (side, left) in [0.0, 200.0].into_iter().enumerate() {
                        let place = Rect::from_min_size(pos2(left, 0.0), vec2(200.0, 100.0));
                        ui.scope_builder(UiBuilder::new().max_rect(place).id_salt(side), |ui| {
                            let shown = ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                                let own = ui.scope_id();
                                let first = ui.button("First");
                                if side == 0 && nth == 2 {
                                    first.request_focus();
                                }
                                ui.allocate_space(vec2(100.0, 600.0));
                                follow(ui, own, 100.0);
                            });
                            if side == 0 {
                                at = shown.state.clamped_offset().y;
                            }
                        });
                    }
                });
            output.drop_without_applying_deltas();
        }
        assert!(at > 100.0, "it went back to {at}");
    }
}
