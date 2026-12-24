//! What the surfaces of the panel are made of: rows under each other, laid out when they come in view and kept until what
//! they say changes.

use super::Wish;
use crate::{
    app::{Order, View},
    diff::{self, CODE},
    markdown,
    order::State,
    sheet::{Act, Look, Setter, Sheet, Sign, meta},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::Time;
use egui::{
    Align2, Color32, FontId, Frame, Id, Key, Margin, Rect, RichText, Role, ScrollArea, Sense, StrokeKind, TextEdit, Ui,
    WidgetInfo, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use std::collections::{HashMap, HashSet};

/// Where the words of a row begin, after its mark, and how far they stay from the right side.
const INSET: f32 = 34.0;
const END: f32 = 14.0;
const LOW: f32 = 34.0;
const TALL: f32 = 54.0;
/// How many of the last lines of a program show.
const OUTPUT: usize = 40;
/// How far a row in a folder goes in.
const STEP: f32 = 16.0;

#[derive(Default)]
pub struct Page {
    /// What a person opened or closed, by its name: not as it is at first.
    flipped: HashSet<String>,
    /// What the rows were laid out from.
    known: Option<(u64, u64, u32, bool)>,
    rows: Vec<Item>,
}

struct Item {
    /// What it is called, and which of those it is. By its place, a press as the rows change would go to another one.
    name: (String, usize),
    tall: f32,
    row: Option<Row>,
    sheet: Option<Sheet>,
}

/// One line of a surface, or two.
#[derive(Default)]
pub struct Row {
    pub mark: Option<Mark>,
    pub title: String,
    pub under: String,
    /// What it says after its title, lower.
    pub after: String,
    /// How many lines came and went, at its end.
    pub tally: (usize, usize),
    /// What it says at its right end, and in which colour when that is not the usual one.
    pub end: String,
    pub ink: Option<Color32>,
    /// How it stands, before that.
    pub state: Option<State>,
    /// Since when it goes on, in place of `end`.
    pub since: Option<Time>,
    /// What a press on it does.
    pub order: Option<Order>,
    /// What can be done with it, under the pointer.
    pub tools: Vec<(char, String, Act)>,
    /// What it says at length.
    pub tip: String,
    pub depth: usize,
    pub quiet: bool,
}

pub enum Mark {
    Icon(char, Color32),
    Sign(Sign),
    /// An icon that is pressed: what it does, by its name.
    Tick(char, Color32, String, Order),
}

/// The rows of a surface, as it adds them.
pub struct Rows<'a> {
    pub set: &'a Setter<'a>,
    pub wide: f32,
    flipped: &'a HashSet<String>,
    items: Vec<Item>,
    /// How many there are of each name.
    names: HashMap<String, usize>,
}

impl Page {
    /// Whether something is open that is closed at first.
    pub fn is_open(&self, key: &str) -> bool {
        self.flipped.contains(key)
    }

    pub fn flip(&mut self, key: &str) {
        if !self.flipped.remove(key) {
            self.flipped.insert(key.into());
        }
        self.known = None;
    }

    /// Draws the rows that `lay` makes, which is only asked again once `revision` is another or the window changed.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        revision: u64,
        orders: &mut Vec<Order>,
        lay: impl FnOnce(&mut Rows),
    ) {
        let wide = ui.available_width();
        let known = (revision, view.store.version, wide.to_bits(), ui.visuals().dark_mode);
        if self.known != Some(known) {
            let (items, names) = (Vec::new(), HashMap::new());
            let mut rows = Rows { set: view.set, wide, flipped: &self.flipped, items, names };
            lay(&mut rows);
            (self.rows, self.known) = (rows.items, Some(known));
        }
        ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, seen| {
            ui.set_height(self.rows.iter().map(|item| item.tall).sum::<f32>() + 12.0);
            let from = ui.min_rect().min;
            let mut top = 0.0;
            for item in &mut self.rows {
                let place = Rect::from_min_size(from + vec2(0.0, top), vec2(wide, item.tall));
                top += item.tall;
                if place.bottom() - from.y >= seen.top() && place.top() - from.y <= seen.bottom() {
                    item.draw(ui, view.set, place, orders);
                }
            }
        });
    }
}

impl Item {
    fn draw(&mut self, ui: &Ui, set: &Setter, place: Rect, orders: &mut Vec<Order>) {
        let id = ui.scope_id().with(&self.name);
        let row = self.row.as_ref();
        if let Some(row) = row {
            let read = ui.interact(place, id.with("tip"), Sense::hover());
            // One that does nothing has no button to say its name.
            if row.order.is_none() {
                let said = format!("{}\n{}", row.title, row.under);
                read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.trim_end()));
            }
            if !row.tip.is_empty() {
                read.on_hover_text(&row.tip);
            }
        }
        let sheet = self.sheet.get_or_insert_with(|| row.map(|row| row.lay(set, place.size())).unwrap_or_default());
        sheet.draw(ui, id, place.min, orders);
    }
}

impl Rows<'_> {
    /// A part of the surface that folds, with how many things it has. Says whether it is open.
    pub fn section(&mut self, name: &str, count: usize) -> bool {
        self.fold(name, count, false)
    }

    /// The same, `closed` until a person opens it.
    pub fn fold(&mut self, name: &str, count: usize, closed: bool) -> bool {
        let (set, theme) = (self.set, self.set.theme);
        let open = self.flipped.contains(name) == closed;
        let mut sheet = Sheet::default();
        let top = if self.items.is_empty() { 4.0 } else { 12.0 };
        let middle = top + 15.0;
        let flip = Order::Panel(Wish::Flip(name.into()));
        sheet.press(Rect::from_min_size(pos2(6.0, top), vec2(self.wide - 12.0, 30.0)), name, Look::Bare, flip);
        let chevron = if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
        sheet.mark(Align2::CENTER_CENTER, pos2(20.0, middle), set.icon(chevron, 13.0, theme.muted));
        let title = set.line(name, Theme::text(Face::Title, TEXT_META, theme.muted), self.wide - 80.0);
        let after = INSET + title.size().x + 7.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(INSET, middle), title);
        if count > 0 {
            sheet.mark(Align2::LEFT_CENTER, pos2(after, middle), meta(set, count.to_string(), theme.suggestion));
        }
        sheet.size.y = top + 32.0;
        self.add(name, sheet.size.y, None, Some(sheet));
        open
    }

    pub fn is_flipped(&self, key: &str) -> bool {
        self.flipped.contains(key)
    }

    pub fn row(&mut self, row: Row) {
        let tall = if row.under.is_empty() { LOW } else { TALL };
        self.add(&row.title.clone(), tall, Some(row), None);
    }

    /// What only this surface has.
    pub fn sheet(&mut self, sheet: Sheet) {
        self.add("", sheet.size.y, None, Some(sheet));
    }

    fn add(&mut self, name: &str, tall: f32, row: Option<Row>, sheet: Option<Sheet>) {
        let nth = self.names.entry(name.into()).or_default();
        *nth += 1;
        self.items.push(Item { name: (name.into(), *nth), tall, row, sheet });
    }

    /// Something in the place of the rows there are none of, or under one of them.
    pub fn words(&mut self, text: &str, ink: Color32) {
        let mut sheet = Sheet::default();
        let format = Theme::text(Face::Text, TEXT_BODY, ink);
        sheet.text(pos2(16.0, 10.0), self.set.text(text, format, self.wide - 32.0));
        sheet.size.y += 8.0;
        self.sheet(sheet);
    }

    /// What there is not, or why nothing can be shown.
    pub fn none(&mut self, text: &str) {
        self.words(text, self.set.theme.muted);
    }

    /// A text under a row, in a card: its first lines, and all of it as it was written once a person opened it.
    pub fn quote(&mut self, key: &str, name: &str, text: &str) {
        let (set, theme) = (self.set, self.set.theme);
        let open = self.flipped.contains(key);
        let width = self.wide - INSET - END - 24.0;
        let from = pos2(INSET + 12.0, 10.0);
        let (mut said, mut sheet) = (Sheet::default(), Sheet::default());
        if open {
            said = markdown::prose(set, text, width, theme.foreground, &mut Vec::new());
        } else {
            let mut job =
                LayoutJob::single_section(text.trim().into(), Theme::text(Face::Text, TEXT_BODY, theme.muted));
            job.wrap = TextWrapping { max_width: width, max_rows: 3, ..TextWrapping::default() };
            said.mark(Align2::LEFT_TOP, pos2(0.0, 0.0), set.job(job));
        }
        let fold = if open { 26.0 } else { 0.0 };
        let card = Rect::from_min_size(pos2(INSET, 2.0), vec2(width + 24.0, said.size.y + 16.0 + fold));
        sheet.fill(card, RADIUS_MD, theme.surface_2, Color32::TRANSPARENT);
        let press = if open { card.with_min_y(card.bottom() - 30.0) } else { card };
        sheet.press(press, name, Look::Bare, Order::Panel(Wish::Flip(key.into())));
        if open {
            sheet.mark(Align2::CENTER_CENTER, press.center(), set.icon(icon::CHEVRON_UP, 14.0, theme.muted));
        }
        sheet.place(&said, from.to_vec2());
        sheet.size.y = card.bottom() + 6.0;
        self.sheet(sheet);
    }

    /// What the last lines of a program say.
    pub fn output(&mut self, text: &str) {
        let (theme, lines) = (self.set.theme, text.trim_end().lines().rev().take(OUTPUT).collect::<Vec<_>>());
        let last = lines.into_iter().rev().collect::<Vec<_>>().join("\n");
        let said = self.set.text(last, Theme::text(Face::Mono, CODE, theme.foreground), self.wide - INSET - END - 24.0);
        let mut sheet = Sheet::default();
        let size = vec2(self.wide - INSET - END, said.size().y + 16.0);
        sheet.fill(Rect::from_min_size(pos2(INSET, 2.0), size), RADIUS_MD, theme.surface_2, Color32::TRANSPARENT);
        sheet.text(pos2(INSET + 12.0, 10.0), said);
        sheet.size.y = size.y + 8.0;
        self.sheet(sheet);
    }

    pub fn wait(&mut self) {
        let mut sheet = Sheet::default();
        sheet.spin(pos2(self.wide / 2.0, 34.0));
        self.sheet(sheet);
    }

    /// Either why there is nothing to show, or that it is on its way.
    pub fn missing(&mut self, problem: Option<&String>) {
        match problem {
            Some(problem) => self.none(problem),
            None => self.wait(),
        }
    }
}

impl Row {
    fn lay(&self, set: &Setter, size: egui::Vec2) -> Sheet {
        let (theme, mut sheet) = (set.theme, Sheet::default());
        let ground = Rect::from_min_size(pos2(6.0, 1.0), size - vec2(12.0, 2.0));
        let (left, right) = (INSET + self.depth as f32 * STEP, size.x - END);
        // Its first line stands a little higher when it has two.
        let middle = if self.under.is_empty() { size.y / 2.0 } else { 18.0 };
        if let Some(order) = &self.order {
            sheet.press(ground, self.title.clone(), Look::Bare, order.clone());
        }
        let at = pos2(left - 14.0, middle);
        match &self.mark {
            Some(Mark::Icon(mark, ink)) => sheet.mark(Align2::CENTER_CENTER, at, set.icon(*mark, 14.0, *ink)),
            Some(Mark::Sign(sign)) => sheet.sign(at, sign.clone()),
            Some(Mark::Tick(mark, ink, name, order)) => {
                let place = Rect::from_center_size(at, vec2(26.0, 26.0));
                sheet.press(place, name.clone(), Look::Bare, order.clone());
                sheet.mark(Align2::CENTER_CENTER, at, set.icon(*mark, 14.0, *ink));
            }
            None => {}
        }
        let mut end = right;
        if self.tally != (0, 0) {
            let tally = diff::tally(set, self.tally);
            end -= tally.size().x + 10.0;
            sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), tally);
        } else if let Some(since) = self.since {
            let turns = self.state.is_some_and(State::is_busy);
            sheet.clock(set, Align2::RIGHT_CENTER, pos2(right - if turns { 19.0 } else { 0.0 }, middle), since, turns);
            end -= 100.0;
        } else if !self.end.is_empty() {
            let said = meta(set, &*self.end, self.ink.unwrap_or(theme.muted));
            end -= said.size().x + 10.0;
            sheet.mark(Align2::RIGHT_CENTER, pos2(right, middle), said);
        }
        let says = |state: &State| self.since.is_none() && !matches!(state, State::New | State::Rests);
        if let Some(state) = self.state.filter(says) {
            sheet.sign(pos2(end, middle), Sign::State(state));
            end -= 16.0;
        }
        let (face, ink) = match (self.under.is_empty(), self.quiet) {
            (true, false) => (Face::Text, theme.foreground),
            (false, false) => (Face::Title, theme.foreground),
            (_, true) => (Face::Text, theme.muted),
        };
        let title = set.line(&*self.title, Theme::text(face, TEXT_BODY, ink), end - left);
        let after = left + title.size().x + 8.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(left, middle), title);
        if !self.after.is_empty() && after < end - 20.0 {
            let said = set.line(&*self.after, Theme::text(Face::Text, TEXT_META, theme.muted), end - after);
            sheet.mark(Align2::LEFT_CENTER, pos2(after, middle), said);
        }
        if !self.under.is_empty() {
            let under = set.line(&*self.under, Theme::text(Face::Text, TEXT_META, theme.muted), right - left);
            sheet.mark(Align2::LEFT_CENTER, pos2(left, 37.0), under);
        }
        if !self.tools.is_empty() {
            sheet.aside(ground, self.tools(set, pos2(right, middle)));
        }
        sheet
    }

    /// Its tools, over what it says at its end.
    fn tools(&self, set: &Setter, right: egui::Pos2) -> Sheet {
        let mut tools = Sheet::default();
        let wide = self.tools.len() as f32 * 30.0;
        let ground = Rect::from_center_size(pos2(right.x - wide / 2.0 + 4.0, right.y), vec2(wide + 6.0, 28.0));
        tools.fill(ground, 6, set.theme.background.blend(set.theme.hover), Color32::TRANSPARENT);
        for (nth, (mark, name, act)) in self.tools.iter().enumerate() {
            let center = pos2(right.x - 11.0 - (self.tools.len() - 1 - nth) as f32 * 30.0, right.y);
            tools.tool(set, center, *mark, name.clone(), act.clone());
        }
        tools
    }
}

/// A field on one line at the edge of a surface. Says when Enter was pressed in it, with something written.
pub fn field(ui: &mut Ui, set: &Setter, place: Rect, (mark, hint): (char, &str), text: &mut String) -> bool {
    let (theme, id) = (set.theme, Id::unique(("panel field", hint)));
    ui.painter().rect(place, RADIUS_MD, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
    let icon = set.icon(mark, 14.0, theme.muted);
    ui.painter().galley(pos2(place.left() + 10.0, place.center().y - icon.size().y / 2.0), icon, theme.muted);
    let inside = Rect::from_min_max(place.min + vec2(32.0, 6.0), place.max - vec2(8.0, 6.0));
    let edit = TextEdit::singleline(text).id(id).frame(Frame::NONE).margin(Margin::ZERO);
    let edit = edit.font(FontId::proportional(TEXT_BODY)).text_color(theme.foreground);
    let hint = RichText::new(hint).color(theme.suggestion);
    let field = ui.place(inside, edit.hint_text(hint).desired_width(inside.width()).align(Align2::LEFT_CENTER));
    field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) && !text.trim().is_empty()
}
