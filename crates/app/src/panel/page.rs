//! What the surfaces of the panel are made of: rows under each other, laid out when they come in view and kept until what
//! they say changes.

mod field;
mod row;
mod rows;
mod walk;
mod whole;

pub use field::{Writes, field, field_id, filter, line, pill};
pub use row::{dropped, kept, step};
pub use whole::nothing;

use crate::{
    app::{Order, View},
    diff::Laid,
    lit,
    order::State,
    sheet::{Act, Setter, Sheet, Sign, meta, whole},
    theme::{Ground, Theme},
};
use api::Time;
use egui::{
    Color32, Event, Id, InputState, Pos2, Rangef, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, accesskit::Action,
    vec2,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// Where the words of a row begin, after its mark, and how far they stay from the right side.
pub(super) const INSET: f32 = 34.0;
pub(super) const END: f32 = 14.0;
/// Over the lines of a file, and under them.
const AROUND: f32 = 4.0;
/// The room left under the last row.
const FOOT: f32 = 12.0;
const LOW: f32 = 34.0;
const TALL: f32 = 54.0;
/// How many of the last lines of a program show.
const OUTPUT: usize = 40;
/// How far a row in a folder goes in.
const STEP: f32 = 16.0;
/// How far from what is in view something is about to be.
const NEAR: f32 = 600.0;

pub struct Page {
    /// What a person opened or closed, by its name: not as it is at first.
    flipped: HashSet<String>,
    /// What the rows were laid out from.
    known: Option<(u64, u64, u32, (u64, usize))>,
    rows: Vec<Item>,
    /// The first row in view and how much of it is above, for it to stay there when what is above it changes.
    first: Option<((String, usize), f32)>,
    /// The row to bring to the top, until a person goes elsewhere.
    goal: Option<String>,
    /// From where to where the rows are in view.
    seen: Rangef,
    /// The row that had the keyboard when they were drawn, and the button of it.
    held: Option<(usize, Id)>,
    scope: Id,
    /// The row the keyboard went to, to bring in view.
    sought: Option<usize>,
    /// The one it goes back to once they are drawn again, by its name.
    wanted: Option<String>,
}

struct Item {
    /// What it is called, and which of those it is. By its place, a press as the rows change would go to another one.
    name: (String, usize),
    tall: f32,
    row: Option<Row>,
    sheet: Option<Sheet>,
    code: Option<Code>,
    /// It is not under the row before it.
    breaks: bool,
}

/// A word in a frame, whose right end is there. Returns its left one.
pub(super) fn chip(ui: &Ui, set: &Setter, right: Pos2, word: &str) -> f32 {
    let said = meta(set, word, set.theme.muted);
    let place = Rect::from_min_size(
        right - vec2(said.size().x + 16.0, said.size().y / 2.0 + 2.0),
        said.size() + vec2(16.0, 4.0),
    );
    ui.painter().rect_filled(place, 6, set.theme.surface_3);
    ui.painter().galley(place.min + vec2(8.0, 2.0), said, set.theme.muted);
    let read = ui.interact(place, Id::unique(("chip", word)), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, word));
    place.left()
}

/// The lines of a file, which are laid out and kept by who shows it.
pub type Code = Rc<RefCell<Laid>>;

/// One line of a surface, or two.
#[derive(Default)]
pub struct Row {
    /// What it is called for [`Page::reach`], when that is not its title.
    pub key: String,
    /// It has something under it, that is open or not: it stays at the top as long as that is in view.
    pub heads: Option<bool>,
    pub mark: Option<Mark>,
    /// The folders before its title, which is in them.
    pub lead: String,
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
    /// The same and more by its second button, for a row that is no file.
    pub menu: Vec<(char, &'static str, Order)>,
    /// What it says at length.
    pub tip: String,
    pub depth: usize,
    pub quiet: bool,
    /// It is done: a line goes through its title.
    pub struck: bool,
    /// It heads what is under it, on a ground of its own.
    pub banner: bool,
    /// What it stands for in the folder of the conversation: it can be told to the agent.
    pub path: String,
    /// It is a folder, that is open or not.
    pub folder: Option<bool>,
    /// What it looks like when that is not one line or two. All the rest of it is then only told.
    pub own: Option<Own>,
}

/// The look of a row that has its own, with the room of it that is pressed and where its tools end.
pub struct Own {
    pub sheet: Sheet,
    pub press: Rect,
    pub tools: Pos2,
}

pub enum Mark {
    Icon(char, Color32),
    Sign(Sign),
    /// One letter on a ground of its colour.
    Letter(char, Color32),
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

/// Takes all of the width, and as much as this of the height, for a page that places what is in it itself. A reader of the
/// screen knows that a page scrolls by what is taken in it.
pub fn takes(ui: &mut Ui, tall: f32) {
    ui.set_min_width(ui.available_width());
    ui.set_height(tall);
}

impl Default for Page {
    fn default() -> Self {
        let (flipped, rows) = (HashSet::new(), Vec::new());
        Self {
            flipped,
            known: None,
            rows,
            first: None,
            goal: None,
            seen: Rangef::new(0.0, 0.0),
            held: None,
            scope: Id::NULL,
            sought: None,
            wanted: None,
        }
    }
}

/// Whether a person goes elsewhere in the page: by hand, or by what reads the window to them.
fn goes_elsewhere(input: &InputState) -> bool {
    let scrolls = |event: &Event| {
        matches!(event, Event::AccessKitActionRequest(asked)
            if matches!(asked.action, Action::ScrollUp | Action::ScrollDown | Action::ScrollIntoView))
    };
    input.smooth_scroll_delta().y != 0.0 || input.pointer.any_pressed() || input.events.iter().any(scrolls)
}

impl Page {
    /// Whether something is open that is closed at first.
    pub fn is_open(&self, key: &str) -> bool {
        self.flipped.contains(key)
    }

    /// Opens what is closed at first.
    pub fn open(&mut self, key: &str) {
        if self.flipped.insert(key.into()) {
            self.known = None;
        }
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
        let known = (revision, view.store.version, wide.to_bits(), view.set.number());
        let changed = self.known != Some(known);
        if changed {
            let (items, names) = (Vec::new(), HashMap::new());
            let mut rows = Rows { set: view.set, wide, flipped: &self.flipped, items, names };
            lay(&mut rows);
            (self.rows, self.known) = (rows.items, Some(known));
        }
        let wanted = self.wanted.take().and_then(|key| self.rows.iter().position(|item| item.name.0 == key));
        if let Some(row) = wanted {
            self.sought = Some(row);
            ui.memory_mut(|memory| memory.request_focus(self.rows[row].named(self.scope)));
        }
        let area = ScrollArea::vertical().auto_shrink(false);
        let area = match self.sought().or_else(|| self.stays(ui, changed)) {
            Some(top) => area.vertical_scroll_offset(top),
            None => area,
        };
        area.show_viewport(ui, |ui, seen| {
            takes(ui, self.rows.iter().map(Item::tall).sum::<f32>() + FOOT);
            self.seen = seen.y_range();
            let from = ui.min_rect().min;
            let place = |top: f32, tall| Rect::from_min_size(from + vec2(0.0, top), vec2(wide, tall));
            let head = self.settle();
            let clip = ui.clip_rect();
            if let Some((head, top)) = head {
                // What is behind it is not there for a finger, nor for what reads the window.
                ui.set_clip_rect(clip.with_min_y(clip.top().max(place(top, self.rows[head].tall()).bottom())));
            }
            (self.held, self.scope) = (None, ui.scope_id());
            let mut top = 0.0;
            for (nth, item) in self.rows.iter_mut().enumerate() {
                let (start, tall) = (top, item.tall());
                top += tall;
                if (top < seen.top() || start > seen.bottom()) && lit::gathers(ui) {
                    item.read(ui, view.set, place(start, tall));
                }
                if top >= seen.top() && start <= seen.bottom() && head.is_none_or(|(head, _)| head != nth) {
                    item.draw(ui, view.set, place(start, tall), orders);
                    let button = item.named(self.scope);
                    if ui.memory(|memory| memory.has_focus(button)) {
                        self.held = Some((nth, button));
                    }
                }
            }
            if let Some((head, top)) = head {
                ui.set_clip_rect(clip);
                let item = &mut self.rows[head];
                let place = place(top, item.tall());
                ui.painter().add(view.set.theme.cover(ui.ctx(), Ground::Page, place, 0));
                ui.painter().hline(place.x_range(), place.bottom(), Theme::hairline(view.set.theme.border));
                item.draw(ui, view.set, place, orders);
            }
        });
    }

    /// Notes which row is the first in view. The one that heads it stays at the top, unless the next one comes there:
    /// says which, and where.
    fn settle(&mut self) -> Option<(usize, f32)> {
        let (mut top, mut head) = (0.0, None);
        self.first = None;
        for (nth, item) in self.rows.iter().enumerate() {
            let (start, tall) = (top, item.tall());
            top += tall;
            if start >= self.seen.min && item.breaks {
                return head.map(|(head, tall)| (head, self.seen.min.min(start - tall)));
            }
            if top > self.seen.min && self.first.is_none() {
                self.first = Some((item.name.clone(), self.seen.min - start));
            }
            if item.breaks {
                let open = item.row.as_ref().and_then(|row| row.heads) == Some(true);
                head = open.then_some((nth, tall));
            }
        }
        head.map(|(head, _)| (head, self.seen.min))
    }

    /// Where the rows have to be, if not where they are: at the one that was asked for, or at the one that was in view
    /// when those above it changed.
    fn stays(&mut self, ui: &Ui, changed: bool) -> Option<f32> {
        self.goal.take_if(|_| ui.input(goes_elsewhere));
        let (goal, first) = (self.goal.as_ref(), self.first.as_ref().filter(|_| changed && self.seen.min > 0.0));
        let is = |item: &Item| match goal {
            Some(goal) => item.name.0 == *goal,
            None => first.is_some_and(|(name, _)| *name == item.name),
        };
        let at = self.rows.iter().position(is)?;
        let within = if goal.is_some() { 0.0 } else { first?.1.min(self.rows[at].tall()) };
        // One near the end cannot come to the top: asked for more than there is, it would be asked for in each frame.
        let last = self.rows.iter().map(Item::tall).sum::<f32>() + FOOT - self.seen.span();
        let top = (self.rows[..at].iter().map(Item::tall).sum::<f32>() + within).min(last.max(0.0));
        ((top - self.seen.min).abs() > 0.5).then_some(top)
    }

    /// Where a row is, from the top of what is in view, and how tall it is.
    pub fn place(&self, key: &str) -> Option<(f32, f32)> {
        let at = self.rows.iter().position(|item| item.name.0 == key)?;
        let top = self.rows[..at].iter().map(Item::tall).sum::<f32>();
        Some((top - self.seen.min, self.rows[at].tall()))
    }

    /// How tall all of it is, once it was drawn.
    pub fn tall(&self) -> f32 {
        if self.rows.is_empty() { f32::INFINITY } else { self.rows.iter().map(Item::tall).sum::<f32>() + 12.0 }
    }

    /// Brings a row to the top, and leaves it there until a person goes elsewhere.
    pub fn reach(&mut self, key: &str) {
        self.goal = Some(key.into());
    }

    #[cfg(test)]
    pub fn goal(&self) -> Option<&str> {
        self.goal.as_deref()
    }

    /// Puts the keyboard back in a row whose details took the place of the list.
    pub fn wants(&mut self, key: String) {
        self.wanted = Some(key);
    }

    /// Whether the end of it is in view, or it has nothing yet.
    pub fn is_at_end(&self) -> bool {
        self.rows.iter().map(Item::tall).sum::<f32>() <= self.seen.max + LOW
    }

    /// What is in view or about to be, by its name.
    pub fn near(&self) -> impl Iterator<Item = &str> {
        let (mut top, seen) = (0.0, self.seen.expand(NEAR));
        self.rows.iter().filter_map(move |item| {
            let place = Rangef::new(top, top + item.tall());
            top = place.max;
            place.intersects(seen).then_some(&*item.name.0)
        })
    }
}

impl Item {
    fn tall(&self) -> f32 {
        self.code.as_ref().map_or(self.tall, |code| code.borrow().tall() + 2.0 * AROUND)
    }

    /// Hands over what it says where it is out of sight, for a copy that goes over it.
    fn read(&self, ui: &Ui, set: &Setter, place: Rect) {
        let id = ui.scope_id().with(&self.name);
        match &self.code {
            Some(code) => code.borrow().read(ui, set, (id, place.min + vec2(0.0, AROUND)), usize::MAX),
            None => self.sheet.iter().for_each(|sheet| sheet.read(ui, id, place.min)),
        }
    }

    fn draw(&mut self, ui: &Ui, set: &Setter, place: Rect, orders: &mut Vec<Order>) {
        let id = ui.scope_id().with(&self.name);
        if let Some(code) = &self.code {
            ui.painter().rect_filled(place, 0, set.theme.surface_2);
            return code.borrow_mut().draw(ui, set, id, place.min + vec2(0.0, AROUND));
        }
        let row = self.row.as_ref();
        if let Some(row) = row {
            let read = ui.interact(place, id.with("tip"), Sense::hover());
            // One that does nothing has no button to say its name.
            if row.order.is_none() {
                let said = format!("{}\n{}", row.title, row.about());
                read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.trim_end()));
            }
            if !row.tip.is_empty() {
                read.on_hover_text(&row.tip);
            }
            row.menu(ui, set, id, place, orders);
        }
        let sheet = self.sheet.get_or_insert_with(|| row.map(|row| row.lay(set, place.size())).unwrap_or_default());
        sheet.draw(ui, id, place.min, orders);
        let about = row.filter(|row| row.order.is_some()).map(Row::about);
        if let Some(about) = about.filter(|about| !about.is_empty()) {
            // Two of one name are told apart by the rest of what they say.
            let said = self.named(ui.scope_id());
            ui.ctx().accesskit_node_builder(said, |node| node.set_description(about));
        }
        if let Some(row) = row.filter(|row| !row.path.is_empty()) {
            row::held(ui, set, self.named(ui.scope_id()), place, row, orders);
        }
    }

    /// Its button, in the page with this name.
    fn named(&self, scope: Id) -> Id {
        scope.with(&self.name).with(whole())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Context, RawInput,
        accesskit::{ActionRequest, NodeId, TreeId},
    };

    #[test]
    fn a_reader_goes_away_from_the_row_that_the_page_was_brought_to() {
        let mut page = Page::default();
        page.reach("row");
        let ctx = Context::default();
        let mut asks = |action: Option<Action>| {
            let (target_tree, target_node) = (TreeId::ROOT, NodeId(1));
            let asked = action.map(|action| ActionRequest { action, target_tree, target_node, data: None });
            let events = asked.into_iter().map(Event::AccessKitActionRequest).collect();
            _ = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| _ = page.stays(ui, false));
            page.goal().is_some()
        };
        assert!(asks(None));
        assert!(asks(Some(Action::Focus)));
        assert!(!asks(Some(Action::ScrollDown)));
    }
}
