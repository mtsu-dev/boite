//! The words a person lights with the pointer, to copy them. A press on anything that is no control begins at the
//! nearest line, and the drag goes on over all that its page says, also over what it scrolls to.
//!
//! The labels of egui begin one only on a word, and forget it once an end of it is no longer drawn. Here an end is a
//! place in the page: which of its items, how far down that item, and which letter.
//!
//! A finger scrolls, and lights the word that it rests on: it goes on from there, and the menu comes as it leaves. What
//! it lit has a grip under each of its ends.

mod edge;
mod grips;
mod paint;
mod units;

use crate::{
    menu,
    outside::{self, SENDS},
    over,
    sheet::Setter,
    texts::{COPY, SEND_TO},
    theme::{Theme, icon},
};
use egui::{
    Color32, Context, CursorIcon, Event, Galley, Id, ImeEvent, Key, LayerId, Modifiers, OutputCommand, Plugin,
    PointerButton, Popup, Pos2, Rect, RectAlign, Response, Role, Sense, SetOpenCommand, Shape, Ui, WidgetInfo,
    epaint::TextShape,
    layers::ShapeIdx,
    pos2,
    style::ScrollAnimation,
    text::CCursor,
    text_selection::{CCursorRange, accesskit_text::update_accesskit_for_text_widget},
    vec2,
};
use std::{cmp::Ordering, sync::Arc};
use units::Unit;

/// What parts some words from those that come after them, in a copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ends {
    #[default]
    Line,
    /// A blank line goes between two paragraphs.
    Paragraph,
    /// A cell of a table, that has another on its right.
    Cell,
    /// A time or a count: it is read, and nobody copies it.
    Never,
}

/// What is lit as one: nothing goes on from one page into another.
#[derive(Clone, Copy)]
pub struct Page {
    pub id: Id,
    /// Where a press begins in it.
    pub shown: Rect,
    /// Which of its items is drawn, and where that begins. A page without items is told by what moved in it.
    pub item: Option<(usize, Pos2)>,
}

/// A place in a page.
#[derive(Clone, Copy, Debug)]
struct Spot {
    id: Id,
    item: usize,
    at: Pos2,
    letter: usize,
}

impl Spot {
    /// The first place of a page, and the last.
    const ENDS: [Self; 2] = [
        Self { id: Id::NULL, item: 0, at: pos2(f32::NEG_INFINITY, f32::NEG_INFINITY), letter: 0 },
        Self { id: Id::NULL, item: usize::MAX, at: pos2(f32::INFINITY, f32::INFINITY), letter: usize::MAX },
    ];

    /// Which of two lines comes first. Half a point is what the sums of a long page may lose.
    fn line(&self, other: &Self) -> Ordering {
        let far = |a: f32, b: f32| if (a - b).abs() < 0.5 { Ordering::Equal } else { a.total_cmp(&b) };
        if self.id == other.id && self.id != Id::NULL {
            return Ordering::Equal;
        }
        let items = self.item.cmp(&other.item);
        items.then_with(|| far(self.at.y, other.at.y)).then_with(|| far(self.at.x, other.at.x))
    }

    fn compare(&self, other: &Self) -> Ordering {
        self.line(other).then(self.letter.cmp(&other.letter))
    }
}

/// Some words that were drawn in this pass, or only read.
struct Line {
    page: Id,
    layer: LayerId,
    id: Id,
    item: usize,
    /// Where they are in their item.
    from: Pos2,
    at: Pos2,
    galley: Arc<Galley>,
    ends: Ends,
    /// Where a press begins at them, what of them is in view, and how far to the right their own room goes.
    shown: Rect,
    clip: Rect,
    right: f32,
    /// None for what is out of sight.
    shape: Option<ShapeIdx>,
    /// Whether what holds the page scrolls it itself.
    items: bool,
}

impl Line {
    fn rect(&self) -> Rect {
        Rect::from_min_size(self.at, self.galley.size())
    }

    fn spot(&self, letter: usize) -> Spot {
        Spot { id: self.id, item: self.item, at: self.from, letter }
    }

    /// Whether a hand can light it: it is in view, and it is of what a copy takes.
    fn can(&self) -> bool {
        self.shape.is_some() && self.ends != Ends::Never && self.rect().expand(1.0).intersects(self.clip)
    }

    /// How far a point is from it: first up or down, then to a side.
    fn far(&self, at: Pos2) -> (f32, f32) {
        let away = |range: egui::Rangef, at: f32| (range.min - at).max(at - range.max).max(0.0);
        let rect = self.rect();
        (away(rect.y_range(), at.y), away(rect.x_range(), at.x))
    }

    /// The letter at that height, or the first or the last of its row for who is beside it.
    fn letter(&self, at: Pos2) -> usize {
        let mut by = at - self.at;
        by.y = by.y.clamp(0.5, (self.galley.size().y - 0.5).max(0.5));
        self.galley.cursor_from_pos(by).index.0
    }

    /// What a press there takes: at more than one letter, the one that is under the pointer counts, and not the place
    /// between two that is the nearest.
    fn around(&self, unit: Unit, at: Pos2) -> [Spot; 2] {
        let mut letter = self.letter(at);
        let place = self.galley.pos_from_cursor(CCursor::new(letter));
        let is_on_row = place.y_range().contains(at.y - self.at.y);
        if unit == Unit::Word && is_on_row && at.x - self.at.x < place.left() {
            letter = letter.saturating_sub(1);
        }
        unit.around(self.galley.text(), letter).map(|letter| self.spot(letter))
    }

    /// The letters of it between two places, if it is between them at all.
    fn between(&self, from: &Spot, to: &Spot) -> Option<(usize, usize)> {
        let own = self.spot(0);
        if self.ends == Ends::Never || own.line(from).is_lt() || own.line(to).is_gt() {
            return None;
        }
        let all = self.galley.end().index.0;
        let first = if own.line(from).is_eq() { from.letter.min(all) } else { 0 };
        let last = if own.line(to).is_eq() { to.letter.min(all) } else { all };
        Some((first, last.max(first)))
    }
}

/// What is lit, from where the press was to where the pointer went: each of them a letter, a word or a paragraph.
struct Held {
    page: Id,
    layer: LayerId,
    from: [Spot; 2],
    to: [Spot; 2],
    unit: Unit,
    /// Where the button went down, while it is.
    pressed: Option<Pos2>,
    /// Whether the pointer went anywhere since.
    moved: bool,
    /// Where the lines of a page without items were, and how far it moved since the press.
    seen: Vec<(Id, Pos2)>,
    drift: egui::Vec2,
    /// A finger lit it, which can move its ends.
    touched: bool,
    /// From that finger to the letters it means, while it holds a grip.
    off: egui::Vec2,
}

impl Held {
    /// What a press there takes.
    fn new((page, layer): (Id, LayerId), spots: [Spot; 2], unit: Unit, pressed: Option<Pos2>) -> Self {
        let (seen, drift, off) = (Vec::new(), egui::Vec2::ZERO, egui::Vec2::ZERO);
        Self { page, layer, from: spots, to: spots, unit, pressed, moved: false, seen, drift, touched: false, off }
    }

    fn range(&self) -> [Spot; 2] {
        let all = [self.from[0], self.from[1], self.to[0], self.to[1]];
        let first = all.iter().copied().min_by(Spot::compare).unwrap_or(all[0]);
        let last = all.iter().copied().max_by(Spot::compare).unwrap_or(all[0]);
        [first, last]
    }

    fn is_empty(&self) -> bool {
        let [first, last] = self.range();
        first.compare(&last).is_eq()
    }

    fn each(&mut self) -> impl Iterator<Item = &mut Spot> {
        self.from.iter_mut().chain(&mut self.to)
    }
}

#[derive(Default)]
pub struct Lit {
    page: Option<Page>,
    /// The pages of this pass, also those that have no words in view.
    pages: Vec<Id>,
    lines: Vec<Line>,
    held: Option<Held>,
    /// The last press: when, where, and which of a row it was.
    last: Option<(f64, Pos2, u32)>,
    /// A copy is asked for in this pass, and what is out of sight is read for it.
    gathers: bool,
    copies: bool,
    /// The menu chose it, for the next pass, and whether that is for another program and not for the clipboard.
    wants: bool,
    sends: bool,
    /// The last press was in a page, and nothing was written since: the box takes the keyboard back by itself, and the
    /// chord for all of it is still for that page.
    aimed: bool,
    /// That chord came in this pass.
    all: bool,
    /// The second button went down on words that are lit, and came up again: its menu opens.
    armed: bool,
    asked: bool,
    /// A finger lights them: when it came down.
    finger: Option<f64>,
    /// Where the words are that it lit: the menu comes beside them, as no pointer is left to say it.
    left: Option<Rect>,
    edge: edge::Edge,
}

fn with<R>(ctx: &Context, reads: impl FnOnce(&mut Lit) -> R) -> Option<R> {
    ctx.with_plugin(reads)
}

/// What is drawn inside is of this page.
pub fn page<R>(ctx: &Context, page: Page, inside: impl FnOnce() -> R) -> R {
    let was = with(ctx, |lit| {
        if !lit.pages.contains(&page.id) {
            lit.pages.push(page.id);
        }
        lit.page.replace(page)
    });
    let done = inside();
    with(ctx, |lit| lit.page = was.flatten());
    done
}

/// The page that is drawn now, or that of the layer when nothing names it.
pub fn here(ui: &Ui) -> Page {
    let shown = ui.clip_rect().intersect(ui.max_rect().expand(BESIDE));
    let own = Page { id: ui.layer_id().id.with("page"), shown, item: None };
    with(ui.ctx(), |lit| lit.page).flatten().unwrap_or(own)
}

/// How far beside what holds some words a press still begins at them, where no page says how far.
const BESIDE: f32 = 24.0;

/// Whether what is out of sight in this page is to be read, for a copy that goes over it.
pub fn gathers(ui: &Ui) -> bool {
    let page = here(ui).id;
    with(ui.ctx(), |lit| lit.gathers && lit.held.as_ref().is_some_and(|held| held.page == page)).unwrap_or_default()
}

/// The words that a copy begins and ends with in this pass, in a page without items. An end of the page is no word.
pub fn reaches(ui: &Ui) -> Option<[Id; 2]> {
    let page = here(ui).id;
    with(ui.ctx(), |lit| lit.goes_over(page)).flatten().map(|ends| ends.map(|spot| spot.id))
}

/// The items that a copy goes over in this pass, the first and the last.
pub fn gathered(ui: &Ui, page: Id) -> Option<(usize, usize)> {
    with(ui.ctx(), |lit| lit.goes_over(page)).flatten().map(|[first, last]| (first.item, last.item))
}

/// How far the page is to scroll for the pointer that drags past its edge: up is more than nothing.
pub fn pulls(ui: &Ui, page: Id) -> f32 {
    with(ui.ctx(), |lit| lit.edge.take(page)).unwrap_or_default()
}

/// Items came before the ones that a page had.
pub fn shifted(ctx: &Context, page: Id, by: usize) {
    with(ctx, |lit| {
        for spot in lit.held.iter_mut().filter(|held| held.page == page).flat_map(Held::each) {
            if spot.id != Id::NULL {
                spot.item += by;
            }
        }
    });
}

/// Words that can be lit, whose own room ends `right` there.
pub fn text(ui: &Ui, id: Id, at: Pos2, (galley, ends): (Arc<Galley>, Ends), right: f32) -> Response {
    let said = ui.interact(Rect::from_min_size(at, galley.size()), id, Sense::hover());
    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, galley.text()));
    lines(ui, id, at, (galley, ends), right, Color32::PLACEHOLDER);
    said
}

/// The same for who says otherwise what they are, in this ink where they have none.
pub fn lines(ui: &Ui, id: Id, at: Pos2, (galley, ends): (Arc<Galley>, Ends), right: f32, ink: Color32) {
    let shape = ui.painter().add(Shape::Text(TextShape::new(at, galley.clone(), ink)));
    add(ui, id, at, (galley, ends), right, Some(shape));
}

/// Words that are out of sight, for a copy that goes over them.
pub fn read(ui: &Ui, id: Id, at: Pos2, galley: Arc<Galley>, ends: Ends) {
    add(ui, id, at, (galley, ends), at.x, None);
}

/// A label of its own, in the place of one of egui.
pub fn label(ui: &mut Ui, galley: Arc<Galley>) -> Response {
    let place = ui.allocate_exact_size(galley.size(), Sense::hover());
    text(ui, place.1.id.with("words"), place.0.min, (galley, Ends::Line), ui.max_rect().right())
}

fn add(ui: &Ui, id: Id, at: Pos2, (galley, ends): (Arc<Galley>, Ends), right: f32, shape: Option<ShapeIdx>) {
    let page = here(ui);
    let (item, origin) = page.item.unwrap_or_default();
    let wide = galley.job.wrap.max_width;
    let right = if wide.is_finite() { right.min(at.x + wide) } else { right };
    let line = Line {
        page: page.id,
        layer: ui.layer_id(),
        id,
        item,
        from: at - origin.to_vec2(),
        at,
        galley,
        ends,
        shown: page.shown,
        clip: ui.clip_rect().intersect(page.shown),
        right: right.max(at.x),
        shape,
        items: page.item.is_some(),
    };
    let pulled = with(ui.ctx(), |lit| {
        let is_end = lit.held.as_ref().is_some_and(|held| held.to.iter().any(|to| to.id == id));
        lit.lines.push(line);
        if is_end && page.item.is_none() { lit.edge.take(page.id) } else { 0.0 }
    });
    // What holds the line that the pointer is at is what scrolls.
    if let Some(by) = pulled.filter(|by| *by != 0.0) {
        ui.scroll_with_delta_animation(vec2(0.0, by), ScrollAnimation::none());
    }
}

/// What the second button opens on words that are lit.
pub fn menu(ui: &Ui, set: &Setter) {
    let (asked, left) = with(ui.ctx(), |lit| (std::mem::take(&mut lit.asked), lit.left)).unwrap_or_default();
    let id = Id::unique("lit");
    let popup = id.with("menu");
    if !asked && !Popup::is_id_open(ui.ctx(), popup) {
        return;
    }
    let from = ui.interact(Rect::NOTHING, id, Sense::hover());
    let shows = Popup::context_menu(&from).id(popup).open_memory(asked.then_some(SetOpenCommand::Bool(true)));
    let shows = if let Some(at) = left {
        shows.anchor(at).align(RectAlign::TOP_START).align_alternatives(&[RectAlign::BOTTOM_START]).gap(8.0)
    } else {
        shows
    };
    shows.frame(crate::theme::raised(ui.style())).show(|ui| {
        if menu::item(ui, set, icon::COPY, set.words.say(COPY)) {
            with(ui.ctx(), |lit| lit.wants = true);
            ui.ctx().request_repaint();
        }
        if SENDS && menu::item(ui, set, icon::SHARE, set.words.say(SEND_TO)) {
            with(ui.ctx(), |lit| (lit.wants, lit.sends) = (true, true));
            ui.ctx().request_repaint();
        }
    });
}

impl Plugin for Lit {
    fn debug_name(&self) -> &'static str {
        "lit"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        self.lines.clear();
        self.pages.clear();
        self.page = None;
        // Before a box reads it.
        self.all = self.takes_all(ui.ctx());
        let (copies, ends) = ui.input(|input| {
            let copies = input.events.iter().any(|event| matches!(event, Event::Copy));
            (copies, input.pointer.button_released(PointerButton::Primary))
        });
        // What is selected can be pasted with the middle button there.
        let settles =
            cfg!(target_os = "linux") && ends && self.held.as_ref().is_some_and(|held| held.pressed.is_some());
        self.copies = copies | std::mem::take(&mut self.wants);
        self.gathers = (self.copies || settles) && self.held.as_ref().is_some_and(|held| !held.is_empty());
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.keep();
        self.press(&ctx);
        self.drag(&ctx);
        self.all();
        self.point(&ctx);
        self.show(&ctx);
        self.copy(&ctx);
    }
}

impl Lit {
    /// What a copy goes over in this pass, of this page: all of it, where the chord for that came just before.
    fn goes_over(&self, page: Id) -> Option<[Spot; 2]> {
        let held = self.held.as_ref().filter(|held| self.gathers && held.page == page)?;
        Some(if self.all { Spot::ENDS } else { held.range() })
    }

    /// Follows what moved in the page since the last pass. What is lit goes with its page.
    fn keep(&mut self) {
        let Some(held) = &mut self.held else { return };
        let page = held.page;
        let is_there = self.pages.contains(&page) || self.lines.iter().any(|line| line.page == page);
        if !is_there {
            self.held = None;
            return;
        }
        if self.lines.iter().any(|line| line.page == page && !line.items) {
            let now: Vec<_> = self
                .lines
                .iter()
                .filter(|line| line.page == page && line.shape.is_some())
                .map(|line| (line.id, line.at))
                .collect();
            let moved = held
                .seen
                .iter()
                .find_map(|(id, was)| now.iter().find(|(other, _)| other == id).map(|(_, now)| *now - *was));
            // All of it is another page than before.
            let Some(moved) = moved.or(held.seen.is_empty().then_some(egui::Vec2::ZERO)) else {
                self.held = None;
                return;
            };
            held.drift += moved;
            held.seen = now;
            for line in self.lines.iter_mut().filter(|line| line.page == page) {
                line.from = line.at - held.drift;
            }
        }
        // A window that is wider now has the same words elsewhere.
        for spot in held.from.iter_mut().chain(&mut held.to) {
            if let Some(line) = self.lines.iter().find(|line| line.id == spot.id) {
                (spot.item, spot.at) = (line.item, line.from);
            }
        }
    }

    /// The line that is the nearest in a page.
    fn nearest(&self, page: Id, layer: LayerId, at: Pos2) -> Option<&Line> {
        let lines = self.lines.iter().filter(|line| line.page == page && line.layer == layer && line.can());
        lines.min_by(|a, b| {
            let (a, b) = (a.far(at), b.far(at));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
    }

    /// The page that a press there is in: the smallest, where one is on another.
    fn under(&self, layer: LayerId, at: Pos2) -> Option<Id> {
        let lines = self.lines.iter().filter(|line| line.layer == layer && line.shown.contains(at) && line.can());
        lines.min_by(|a, b| a.shown.area().total_cmp(&b.shown.area())).map(|line| line.page)
    }

    fn press(&mut self, ctx: &Context) {
        let let_go = ctx.input(|input| input.pointer.button_released(PointerButton::Secondary));
        if let_go && std::mem::take(&mut self.armed) {
            (self.asked, self.left) = (true, None);
            ctx.request_repaint();
        }
        let (pressed, second, at, now, shift, touched) = ctx.input(|input| {
            let pointer = &input.pointer;
            let [first, second] =
                [PointerButton::Primary, PointerButton::Secondary].map(|button| pointer.button_pressed(button));
            (first, second, pointer.interact_pos(), input.time, input.modifiers.shift, input.any_touches())
        });
        if touched {
            self.touch(ctx, pressed);
            return;
        }
        let Some(at) = at.filter(|_| pressed || second) else { return };
        let layer = ctx.layer_id_at(at).unwrap_or(LayerId::background());
        let is_free = !ctx.egui_is_using_pointer();
        if second {
            self.armed = is_free && self.is_lit(layer, at);
            return;
        }
        let page = self.under(layer, at).filter(|_| is_free);
        self.aimed = page.is_some();
        let Some(line) = page.and_then(|page| self.nearest(page, layer, at)) else {
            // A menu and what floats over a page leave what is lit in it.
            if layer.order == egui::Order::Background || self.lines.iter().any(|line| line.layer == layer) {
                self.held = None;
            }
            return;
        };
        let near = |(then, there, _): &(f64, Pos2, u32)| now - then < 0.5 && there.distance(at) < 6.0;
        let count = self.last.filter(near).map_or(1, |(.., count)| count + 1);
        let unit = Unit::of(count);
        let spots = line.around(unit, at);
        let page = line.page;
        self.last = Some((now, at, count));
        match self.held.as_mut().filter(|held| shift && held.page == page) {
            Some(held) => (held.to, held.unit, held.pressed, held.moved) = (spots, unit, Some(at), false),
            None => {
                self.held = Some(Held::new((page, layer), spots, unit, Some(at)));
                // From here on, where the lines are now is where they are in the page.
                self.keep();
            }
        }
        ctx.request_repaint();
    }

    /// What a finger does: it puts out what is lit as it comes down, and lights a word once it rested on it.
    fn touch(&mut self, ctx: &Context, pressed: bool) {
        let rests = ctx.options(|options| options.input_options.max_click_duration);
        let (from, since, far, now) = ctx.input(|input| {
            let pointer = &input.pointer;
            (pointer.press_origin(), pointer.press_start_time(), pointer.total_drag_delta(), input.time)
        });
        let Some((at, since)) = from.zip(since) else { return };
        let layer = ctx.layer_id_at(at).unwrap_or(LayerId::background());
        if pressed && self.held.as_ref().is_some_and(|held| held.layer == layer) {
            if self.grip(at) {
                self.finger = Some(since);
                ctx.stop_dragging();
                ctx.request_repaint();
                return;
            }
            self.held = None;
            ctx.request_repaint();
        }
        let is_still = far.is_some_and(|far| far.length() < 8.0);
        if self.finger == Some(since) || now - since <= rests || !is_still {
            return;
        }
        let line = self.under(layer, at).and_then(|page| self.nearest(page, layer, at));
        let Some(line) = line.filter(|line| line.rect().expand(6.0).contains(at)) else { return };
        let (spots, page) = (line.around(Unit::Word, at), line.page);
        self.finger = Some(since);
        self.held = Some(Held { touched: true, ..Held::new((page, layer), spots, Unit::Word, Some(at)) });
        self.keep();
        over::taps();
        // The page stays under it from here on.
        ctx.stop_dragging();
        ctx.request_repaint();
    }

    fn drag(&mut self, ctx: &Context) {
        let (down, at, time) = ctx.input(|input| {
            (input.pointer.button_down(PointerButton::Primary), input.pointer.interact_pos(), input.stable_dt)
        });
        let Some(held) = &mut self.held else { return };
        let Some((from, at)) = held.pressed.zip(at) else { return };
        held.moved |= from.distance(at) > 3.0;
        if held.moved {
            // What was pulled was no click: the next press is the first of its own.
            self.last = None;
            let (page, layer, unit, meant) = (held.page, held.layer, held.unit, at + held.off);
            let spots = self.nearest(page, layer, meant).map(|line| {
                (
                    line.around(unit, meant),
                    line.shown,
                    if line.items { line.shown } else { line.clip },
                    (line.id, line.at.y),
                )
            });
            if let (Some((spots, shown, clip, first)), Some(held)) = (spots, &mut self.held) {
                held.to = spots;
                let view = Rect::from_x_y_ranges(shown.x_range(), clip.y_range());
                if down && self.edge.pull(page, view, at, time, first) {
                    ctx.request_repaint();
                }
            }
        }
        if !down && let Some(held) = &mut self.held {
            let is_lit = self.finger.take().is_some() && !held.is_empty();
            held.pressed = None;
            self.edge = edge::Edge::default();
            if is_lit {
                (self.asked, self.left) = (true, Some(self.around(at)));
                ctx.request_repaint();
            }
        }
    }

    /// Whether the chord for all of it is for a page, and not for what has the keyboard.
    fn takes_all(&mut self, ctx: &Context) -> bool {
        // A keyboard that composes says that it has nothing yet as soon as the box is held.
        let writes =
            |event: &Event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(ImeEvent::Commit(_)));
        self.aimed &= !ctx.input(|input| input.events.iter().any(writes));
        let held = ctx.memory(|memory| memory.focused());
        let is_free = held.is_none_or(|held| {
            held == crate::conversation::landing() || self.aimed && held == crate::composer::field()
        });
        is_free && ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::A))
    }

    /// Lights all of the page that was pressed last, or of the conversation.
    fn all(&mut self) {
        if !std::mem::take(&mut self.all) {
            return;
        }
        let page = self.held.as_ref().map(|held| (held.page, held.layer));
        let page = page.or_else(|| {
            let mut lines = self.lines.iter();
            lines.find(|line| line.items).map(|line| (line.page, line.layer))
        });
        let Some((page, layer)) = page else { return };
        let [first, last] = Spot::ENDS;
        let (seen, drift) = self.held.take().map(|held| (held.seen, held.drift)).unwrap_or_default();
        let all = Held::new((page, layer), [first; 2], Unit::Letter, None);
        self.held = Some(Held { to: [last; 2], seen, drift, ..all });
    }

    /// The shape of the pointer: that of a text over the words and in the rest of their lines.
    fn point(&self, ctx: &Context) {
        let drags = self.held.as_ref().is_some_and(|held| held.pressed.is_some() && held.moved);
        let Some(at) = ctx.input(|input| input.pointer.latest_pos()) else { return };
        let is_free =
            drags || !ctx.egui_is_using_pointer() && ctx.output(|output| output.cursor_icon) == <_>::default();
        let layer = ctx.layer_id_at(at).unwrap_or(LayerId::background());
        let is_over = |line: &Line| {
            line.layer == layer
                && line.can()
                && line.clip.contains(at)
                && line.rect().with_max_x(line.right).contains(at)
        };
        if is_free && (drags || self.lines.iter().any(is_over)) {
            ctx.set_cursor_icon(CursorIcon::Text);
        }
    }

    /// The lines that are lit, in the order of the page, and which letters of each.
    fn lit(&self) -> Vec<(&Line, usize, usize)> {
        let Some(held) = self.held.as_ref().filter(|held| !held.is_empty()) else { return Vec::new() };
        let [from, to] = held.range();
        let own = self.lines.iter().filter(|line| line.page == held.page && line.layer == held.layer);
        own.filter_map(|line| line.between(&from, &to).map(|(first, last)| (line, first, last))).collect()
    }

    fn is_lit(&self, layer: LayerId, at: Pos2) -> bool {
        self.lit().iter().any(|(line, first, last)| {
            line.layer == layer && first < last && line.clip.contains(at) && line.rect().contains(at) && {
                let letter = line.letter(at);
                (*first..=*last).contains(&letter)
            }
        })
    }

    fn show(&self, ctx: &Context) {
        let lit = self.lit();
        for (line, first, last) in &lit {
            let Some(shape) = line.shape.filter(|_| first < last) else { continue };
            let color = Theme::of(ctx).selection;
            ctx.graphics_mut(|layers| {
                let Some(list) = layers.get_mut(line.layer) else { return };
                list.mutate_shape(shape, |clipped| {
                    if let Shape::Text(text) = &mut clipped.shape {
                        paint::light(&mut text.galley, color, (*first, *last));
                    }
                });
            });
        }
        self.grips(ctx);
        for line in self.lines.iter().filter(|line| line.shape.is_some()) {
            let range = lit.iter().find(|(other, ..)| other.id == line.id);
            let range = range.map(|(_, first, last)| CCursorRange::two(CCursor::new(*first), CCursor::new(*last)));
            let place = egui::emath::TSTransform::from_translation(line.at.to_vec2());
            update_accesskit_for_text_widget(ctx, line.id, range, place, &line.galley);
        }
    }

    fn copy(&mut self, ctx: &Context) {
        let copies = std::mem::take(&mut self.copies);
        let sends = copies && std::mem::take(&mut self.sends);
        if !std::mem::take(&mut self.gathers) {
            return;
        }
        let said = said(self.lit());
        if sends && !said.is_empty() {
            return outside::says(&said);
        }
        // A box that has words of its own selected said them already.
        let is_said =
            ctx.output(|output| output.commands.iter().any(|command| matches!(command, OutputCommand::CopyText(_))));
        if !said.is_empty() && !is_said {
            let settles = OutputCommand::TextSelectionSettled(said.clone());
            ctx.send_cmd(if copies { OutputCommand::CopyText(said) } else { settles });
        }
    }
}

/// What a copy of these lines says.
fn said(mut lit: Vec<(&Line, usize, usize)>) -> String {
    lit.sort_by(|(a, ..), (b, ..)| a.spot(0).line(&b.spot(0)));
    // An end that has no letter of its line has nothing of it.
    let none = |(_, first, last): &(&Line, usize, usize)| first == last;
    while lit.last().is_some_and(none) {
        lit.pop();
    }
    let mut said = String::new();
    let mut before: Option<&Line> = None;
    for (line, first, last) in lit.into_iter().skip_while(none) {
        said.push_str(match before {
            None => "",
            Some(before) if before.item != line.item => "\n\n",
            Some(before) => match before.ends {
                Ends::Paragraph => "\n\n",
                Ends::Cell => "\t",
                Ends::Line | Ends::Never => "\n",
            },
        });
        said.extend(line.galley.text().chars().skip(first).take(last - first));
        before = Some(line);
    }
    said
}
