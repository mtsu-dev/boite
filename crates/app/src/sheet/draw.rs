//! A sheet on the screen: what is painted, and what can be pressed.

use super::{Act, Look, Piece, Setter, Sheet, Sign, TOOL, ink, part, press, taken};
use crate::{
    app::Order,
    card,
    lit::{self, Ends},
    logo,
    markdown::Target,
    menu,
    motion::{self, Arrival, arrive},
    shown::{film, live::Live, sound},
    state,
    texts::Text,
    theme::{self, Face, TEXT_META, Theme},
    words::Words,
};
use api::Time;
use egui::{
    Color32, FontId, Galley, Id, Painter, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use std::{rc::Rc, sync::Arc, time::Duration};

pub const IS_COPIED: Text = Text("Copied", "Copié");

/// What the pieces of a sheet are known by, each by its place among those of its kind: a word or a sign that comes before
/// a button while a person holds it takes nothing from the press.
#[derive(Default)]
struct Known {
    pressed: usize,
    parts: usize,
    asides: usize,
}

impl Known {
    fn pressed(&mut self, id: Id, number: usize, about: Option<Id>) -> Id {
        self.pressed += 1;
        match about {
            Some(about) => id.with(about),
            // Whoever gives the keyboard to a row knows its button by this.
            None if number == 0 => id.with(number),
            None => id.with(("pressed", self.pressed)),
        }
    }

    fn part(&mut self, id: Id) -> Id {
        self.parts += 1;
        id.with(("part", self.parts))
    }

    fn aside(&mut self, id: Id) -> Id {
        self.asides += 1;
        id.with(("aside", self.asides))
    }
}

impl Sheet {
    pub fn told(&mut self, rect: Rect, name: impl Into<String>, tells: bool) {
        self.pieces.push(Piece::Told { rect, name: name.into(), tells });
    }

    /// A small button that is an icon, around there.
    pub fn tool(&mut self, set: &Setter, center: Pos2, icon: char, name: impl Into<String>, act: Act) {
        let (icon, said, words) = (Some(icon), None, set.words);
        self.pieces.push(Piece::Tool { center, icon, said, name: name.into(), act, words, about: None });
        self.reach(center + TOOL / 2.0);
    }

    /// A small button that shows a word, after its icon if it has one, and whose right end is there. Says where it
    /// begins.
    pub fn word(
        &mut self,
        set: &Setter,
        (right, middle): (f32, f32),
        icon: Option<char>,
        (said, name): (&'static str, &str),
        act: Act,
    ) -> f32 {
        let size = worded(set, icon, said);
        let center = pos2(right - size.x / 2.0, middle);
        self.pieces.push(Piece::Tool {
            center,
            icon,
            said: Some(said),
            name: name.into(),
            act,
            words: set.words,
            about: None,
        });
        self.reach(center + size / 2.0);
        right - size.x
    }

    /// The room of a page that an agent published.
    pub fn live(&mut self, rect: Rect, live: Live) {
        self.pieces.push(Piece::Live { rect, live: Rc::new(live) });
    }

    /// Draws it for who only looks.
    pub fn paint(&self, painter: &Painter, origin: Pos2) {
        let by = origin.to_vec2();
        for piece in &self.pieces {
            match piece {
                Piece::Fill { rect, corners, fill, edge } => {
                    painter.rect(
                        rect.translate(by),
                        *corners,
                        *fill,
                        Theme::hairline(fill.blend(*edge)),
                        StrokeKind::Inside,
                    );
                }
                Piece::Mark { at, galley } | Piece::Name { at, galley } | Piece::Text { at, galley, .. } => {
                    painter.galley(*at + by, galley.clone(), Color32::PLACEHOLDER);
                }
                Piece::Code { at, code, .. } => {
                    painter.galley(*at + by, code.plain.clone(), Color32::PLACEHOLDER);
                }
                Piece::Shape(shape) => drop(painter.add(moved(shape, by))),
                Piece::Part { at, sheet, .. } => sheet.paint(painter, *at + by),
                Piece::Press { .. }
                | Piece::Link { .. }
                | Piece::Sound { .. }
                | Piece::Film { .. }
                | Piece::Told { .. }
                | Piece::Live { .. }
                | Piece::Aside { .. }
                | Piece::Picture { .. }
                | Piece::Tool { .. }
                | Piece::Sign { .. }
                | Piece::Clock { .. }
                | Piece::Sweep { .. }
                | Piece::Spin { .. } => {}
            }
        }
    }

    /// Draws it, and says what was pressed.
    pub fn draw(&self, ui: &Ui, id: Id, origin: Pos2, orders: &mut Vec<Order>) {
        let theme = &Theme::of(ui.ctx());
        let by = origin.to_vec2();
        let mut known = Known::default();
        for (number, piece) in self.pieces.iter().enumerate() {
            match piece {
                Piece::Fill { rect, corners, fill, edge } => {
                    ui.painter().rect(
                        rect.translate(by),
                        *corners,
                        *fill,
                        Theme::hairline(fill.blend(*edge)),
                        StrokeKind::Inside,
                    );
                }
                Piece::Shape(shape) => drop(ui.painter().add(moved(shape, by))),
                Piece::Mark { at, galley } | Piece::Name { at, galley } => {
                    ui.painter().galley(*at + by, galley.clone(), Color32::PLACEHOLDER);
                }
                Piece::Text { at, galley, ends } => {
                    let right = origin.x + self.size.x.max(at.x + galley.size().x);
                    lit::text(ui, id.with(number), *at + by, (galley.clone(), *ends), right);
                }
                Piece::Code { at, code, ends } => {
                    let seen = ui.is_rect_visible(Rect::from_min_size(*at + by, code.plain.size()));
                    let galley = if seen { code.galley(ui.ctx()) } else { code.plain.clone() };
                    lit::text(ui, id.with(number), *at + by, (galley, *ends), origin.x + self.size.x);
                }
                Piece::Press { rect, name, look, order, hint, about } => {
                    let id = known.pressed(id, number, *about);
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
                    let id = known.pressed(id, number, None);
                    link(ui, &set, id, (rect.translate(by), name), target, orders);
                }
                Piece::Tool { center, icon, said, name, act, words, about } => {
                    let set = Setter { ctx: ui.ctx(), theme, words };
                    let id = known.pressed(id, number, *about);
                    tool(ui, &set, id, *center + by, (*icon, *said, name), act, orders);
                }
                Piece::Sign { at, sign } => match sign {
                    Sign::Agent(id, name) | Sign::Framed(id, name) => {
                        let set = Setter { ctx: ui.ctx(), theme, words: Words::of("en") };
                        let size = if matches!(sign, Sign::Framed(..)) { 20.0 } else { 14.0 };
                        logo::show(ui, &set, id, name, *at + by, size);
                    }
                    Sign::State(state) => {
                        state::mark(ui, &Setter { ctx: ui.ctx(), theme, words: Words::of("en") }, *state, *at + by);
                    }
                    Sign::Project(project) => {
                        let set = Setter { ctx: ui.ctx(), theme, words: Words::of("en") };
                        card::sized(ui, &set, project, *at + by, 16.0);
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
                    let id = known.pressed(id, number, None);
                    sound::show(ui, &set, (id, rect.translate(by)), (*of, name), orders);
                }
                Piece::Film { rect, film, corners, words } => {
                    let set = Setter { ctx: ui.ctx(), theme, words };
                    let id = known.pressed(id, number, None);
                    film::inline(ui, &set, (id, rect.translate(by)), film, *corners, orders);
                }
                Piece::Live { rect, live } => live.show(ui, rect.translate(by), orders),
                Piece::Spin { at } => spinner(ui, *at + by, 5.0, theme.accent_text),
                Piece::Sweep { rect } => sweep(ui, rect.translate(by), theme),
                Piece::Told { rect, name, tells } => {
                    let said = ui.interact(rect.translate(by), id.with(number), Sense::hover());
                    said.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
                    if *tells {
                        said.on_hover_text(name);
                    }
                }
                Piece::Aside { over, sheet } => {
                    let id = known.aside(id);
                    let held = ui.memory(egui::Memory::focused).is_some_and(|held| sheet.holds(id, held));
                    let mut aside = part(ui, id.with("aside"), ui.clip_rect());
                    if !held && !ui.rect_contains_pointer(over.translate(by)) {
                        aside.set_opacity(0.0);
                    }
                    sheet.draw(&aside, id, origin, orders);
                }
                Piece::Part { at, sheet, begun, .. } => {
                    let place = Rect::from_min_size(*at + by, sheet.size).expand(AROUND);
                    let id = known.part(id);
                    if ui.is_rect_visible(place) {
                        let mut draw = || sheet.draw(ui, id, *at + by, orders);
                        match begun {
                            Some(begun) => arrive((ui.ctx(), ui.layer_id()), Arrival::WORDS, *begun, draw),
                            None => draw(),
                        }
                    } else if lit::gathers(ui) {
                        sheet.read(ui, id, *at + by);
                    }
                }
            }
        }
    }
}

impl Sheet {
    /// Hands over what it says where it is out of sight, for a copy that goes over it.
    pub fn read(&self, ui: &Ui, id: Id, origin: Pos2) {
        let by = origin.to_vec2();
        let mut known = Known::default();
        for (number, piece) in self.pieces.iter().enumerate() {
            match piece {
                Piece::Text { at, galley, ends } => lit::read(ui, id.with(number), *at + by, galley.clone(), *ends),
                Piece::Code { at, code, ends } => {
                    lit::read(ui, id.with(number), *at + by, code.plain.clone(), *ends);
                }
                Piece::Part { at, sheet, .. } => sheet.read(ui, known.part(id), *at + by),
                _ => {}
            }
        }
    }

    /// Whether one of its buttons has this name of the keyboard.
    fn holds(&self, id: Id, held: Id) -> bool {
        let mut known = Known::default();
        self.pieces.iter().enumerate().any(|(number, piece)| match piece {
            Piece::Press { about, .. } | Piece::Tool { about, .. } => known.pressed(id, number, *about) == held,
            Piece::Link { .. } | Piece::Sound { .. } | Piece::Film { .. } => known.pressed(id, number, None) == held,
            _ => false,
        })
    }

    /// What parts its last words from those after them, in a copy.
    pub fn ends(&mut self, with: Ends) {
        let last = self.pieces.iter_mut().rev().find_map(|piece| match piece {
            Piece::Text { ends, .. } | Piece::Code { ends, .. } => Some(ends),
            _ => None,
        });
        last.into_iter().for_each(|ends| *ends = with);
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

/// How long the short line takes from one end of its line to the other, and its pace.
const SWEEP: f64 = 1.8;
const PACE: [f32; 4] = [0.42, 0.0, 0.58, 1.0];

/// A thin line in which a shorter one goes by, again and again. It stays where it is for who wants nothing to move.
fn sweep(ui: &Ui, rect: Rect, theme: &Theme) {
    ui.painter().rect_filled(rect, 2, theme.surface_3);
    let wide = rect.width() * 0.4;
    let mut left = rect.left();
    if !motion::is_still(ui.ctx()) {
        let share = (ui.input(|input| input.time) % SWEEP / SWEEP) as f32;
        left += wide * (3.5 * motion::bezier(PACE, share) - 1.0);
        ui.ctx().request_repaint_after_secs(1.0 / 27.0);
    }
    let bar = Rect::from_min_size(pos2(left, rect.top()), vec2(wide, rect.height()));
    ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)).rect_filled(bar, 2, theme.accent);
}

/// Text of the size of times and counts.
pub fn meta(set: &Setter, text: impl Into<String>, color: Color32) -> Arc<Galley> {
    set.line(text, Theme::text(Face::Text, TEXT_META, color), f32::INFINITY)
}

/// How far what a part draws may reach out of its size.
const AROUND: f32 = 40.0;

fn moved(shape: &Shape, by: Vec2) -> Shape {
    let mut shape = shape.clone();
    shape.translate(by);
    shape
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

/// The room of a small button that shows a word.
fn worded(set: &Setter, icon: Option<char>, said: &str) -> Vec2 {
    let around = if icon.is_some() { 16.0 + 14.0 + 5.0 } else { 22.0 };
    vec2(meta(set, said, set.theme.muted).size().x + around, 26.0)
}

/// How long a button says that it copied.
pub const COPIED: f64 = 1.5;

pub(super) fn tool(
    ui: &Ui,
    set: &Setter,
    id: Id,
    center: Pos2,
    (icon, said, name): (Option<char>, Option<&'static str>, &str),
    act: &Act,
    orders: &mut Vec<Order>,
) {
    let place = Rect::from_center_size(center, said.map_or(TOOL, |said| worded(set, icon, said)));
    let pressed = press(ui, id, place, name, Look::Bare, set.theme);
    let (now, taken) = (ui.input(|input| input.time), taken(ui, &pressed, icon.unwrap_or_default()));
    match act {
        Act::Does(order) if taken => {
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
    let icon = if copied { icon.map(|_| theme::icon::CHECK) } else { icon };
    let ink = ink(ui, &pressed, set.theme);
    let mark = icon.map(|icon| set.icon(icon, if said.is_some() { 14.0 } else { 16.0 }, ink));
    let Some(said) = said else {
        if let Some(mark) = mark {
            ui.painter().galley(center - mark.size() / 2.0, mark, ink);
        }
        pressed.on_hover_text(if copied { set.words.say(IS_COPIED) } else { name });
        return;
    };
    let shown = meta(set, if copied { set.words.say(IS_COPIED) } else { said }, ink);
    let mut middle = center;
    if let Some(mark) = mark {
        let from = place.left() + 15.0 - mark.size().x / 2.0;
        ui.painter().galley(pos2(from, center.y - mark.size().y / 2.0), mark, ink);
        middle.x += 9.5;
    }
    ui.painter().galley(middle - shown.size() / 2.0, shown, ink);
    if name != said {
        pressed.on_hover_text(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton};
    use egui_kittest::Harness;

    #[test]
    fn a_word_that_comes_beside_a_pressed_button_takes_nothing_from_it() {
        let row = |ui: &mut Ui, (words, orders): &mut (usize, Vec<Order>)| {
            if ui.ctx().cumulative_frame_nr() == 0 {
                return Theme::install(ui.ctx());
            }
            let theme = &Theme::of(ui.ctx());
            let set = Setter { ctx: ui.ctx(), theme, words: Words::of("en") };
            let place = Rect::from_min_size(Pos2::ZERO, vec2(300.0, 40.0));
            let (mut sheet, mut tools) = (Sheet::default(), Sheet::default());
            for _ in 0..*words {
                sheet.mark(egui::Align2::LEFT_TOP, Pos2::ZERO, meta(&set, "12 tokens", theme.muted));
            }
            sheet.press(place.with_max_x(100.0), "Open", Look::Bare, Order::Write("Open".into()));
            tools.tool(&set, pos2(200.0, 20.0), theme::icon::CLOSE, "Stop", Act::Does(Order::Write("Stop".into())));
            sheet.aside(place, tools);
            sheet.draw(ui, Id::unique("a row"), Pos2::ZERO, orders);
        };
        let mut window = Harness::new_ui_state(row, (1, Vec::new()));
        window.run_steps(3);
        for (x, does) in [(50.0, "Open"), (200.0, "Stop")] {
            for pressed in [true, false] {
                let (pos, button, modifiers) = (pos2(x, 20.0), PointerButton::Primary, Modifiers::NONE);
                window.event(Event::PointerMoved(pos));
                window.event(Event::PointerButton { pos, button, pressed, modifiers });
                window.step();
                window.state_mut().0 += usize::from(pressed);
                window.step();
            }
            let orders = std::mem::take(&mut window.state_mut().1);
            assert!(matches!(&*orders, [Order::Write(said)] if **said == *does), "{does}");
        }
    }

    #[test]
    fn a_button_that_comes_under_a_pressed_pointer_is_not_pressed() {
        let row = |ui: &mut Ui, (both, orders): &mut (bool, Vec<Order>)| {
            // Its letters are there from the second frame on.
            if ui.ctx().cumulative_frame_nr() == 0 {
                return Theme::install(ui.ctx());
            }
            let theme = &Theme::of(ui.ctx());
            let set = Setter { ctx: ui.ctx(), theme, words: Words::of("en") };
            let (mut sheet, mut right) = (Sheet::default(), 300.0);
            for name in ["Answer", "Skip"].into_iter().skip(usize::from(!*both)) {
                right = sheet.button(&set, right, 20.0, name, Look::Outline, Order::Write(name.into())) - 8.0;
            }
            sheet.about(Id::unique("a question"));
            sheet.draw(ui, Id::unique("a card"), Pos2::ZERO, orders);
        };
        let pos = pos2(290.0, 20.0);
        let click = |window: &mut Harness<(bool, Vec<Order>)>, changes: bool| {
            for pressed in [true, false] {
                window.event(Event::PointerMoved(pos));
                let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
                window.event(Event::PointerButton { pos, button, pressed, modifiers });
                window.step();
                window.state_mut().0 ^= changes && pressed;
                window.step();
            }
        };
        let mut window = Harness::new_ui_state(row, (true, Vec::new()));
        window.run_steps(3);
        click(&mut window, true);
        assert!(window.state().1.is_empty(), "the press was for the button that was there");
        click(&mut window, false);
        assert!(matches!(&window.state().1[..], [Order::Write(name)] if name == "Skip"));
    }
}
