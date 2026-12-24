//! The card that comes over the window to find one thing in: a field, and under it what answers what is written there,
//! taken with the arrows and Enter, or with a press.

use crate::{
    app::Order,
    card::tile,
    cut,
    order::State,
    sheet::{Look, Setter, press},
    state,
    texts::{CLOSE, OPEN, Text},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::projects::Project;
use egui::{
    Align2, Color32, FontId, Frame, Galley, Id, Key, Margin, Modal, Modifiers, Rect, RichText, ScrollArea, Sense,
    StrokeKind, TextEdit, TextFormat, Ui, pos2, text::LayoutJob, vec2,
};
use std::sync::Arc;

const MOVE_ON: Text = Text("Move", "Naviguer");
const ENTER: Text = Text("Enter", "Entrée");
const ESCAPE: Text = Text("Esc", "Échap");
const NOTHING: Text = Text("Nothing matches.", "Rien ne correspond.");
const WIDE: f32 = 558.0;
const HEAD: f32 = 52.0;
const TALL: f32 = 428.0;
const FOOT: f32 = 38.0;
const GROUP: f32 = 32.0;

#[derive(Default)]
pub struct Palette {
    pub written: String,
    at: usize,
}

/// One thing to take, and what it gives.
pub struct Line<'a> {
    /// What it is one of. Lines of the same group follow each other under its name.
    pub group: &'a str,
    /// The project whose tile it has, or none for what has a mark.
    pub project: Option<&'a Project>,
    pub mark: char,
    pub title: &'a str,
    /// After the title, as long as there is room.
    pub beside: &'a str,
    /// Under the title.
    pub about: String,
    pub end: &'a str,
    /// When it was last spoken in, or the keys that do the same.
    pub last: String,
    pub state: State,
    /// It is what the person has now.
    pub on: bool,
    pub order: Order,
}

impl Default for Line<'_> {
    fn default() -> Self {
        Self {
            group: "",
            project: None,
            mark: icon::FOLDER_PLUS,
            title: "",
            beside: "",
            about: String::new(),
            end: "",
            last: String::new(),
            state: State::Rests,
            on: false,
            order: Order::Back,
        }
    }
}

impl Line<'_> {
    fn height(&self) -> f32 {
        if self.about.is_empty() { 32.0 } else { 48.0 }
    }
}

impl Palette {
    /// Goes back to the first line: what is found is something else.
    pub fn begin(&mut self) {
        self.at = 0;
    }

    /// Draws it with what `find` has for what is written. Says whether it stays.
    pub fn show<'a>(
        &mut self,
        ui: &Ui,
        set: &Setter,
        hint: &str,
        find: impl FnOnce(&str) -> Vec<Line<'a>>,
        orders: &mut Vec<Order>,
    ) -> bool {
        let id = Id::unique("palette");
        let frame = Frame::popup(ui.style()).corner_radius(RADIUS_LG).inner_margin(Margin::ZERO);
        let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, 120.0));
        let shown = Modal::new(id).area(area).frame(frame).show(ui.ctx(), |ui| {
            let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            let (up, down, enter) = (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter));
            self.field(ui, set, hint);
            let mut lines = find(self.written.trim());
            self.at = match (up, down, lines.len()) {
                (_, _, 0) => 0,
                (true, _, count) => (self.at + count - 1) % count,
                (_, true, count) => (self.at + 1) % count,
                (_, _, count) => self.at.min(count - 1),
            };
            let pressed = self.list(ui, set, &lines, up || down);
            foot(ui, set);
            let taken = pressed.or(enter.then_some(self.at)).filter(|at| *at < lines.len());
            taken.map(|at| orders.push(lines.swap_remove(at).order)).is_some()
        });
        !(shown.inner || shown.should_close())
    }

    fn field(&mut self, ui: &mut Ui, set: &Setter, hint: &str) {
        let theme = set.theme;
        let place = ui.allocate_response(vec2(WIDE, HEAD), Sense::hover()).rect;
        let mark = set.icon(icon::SEARCH, 16.0, theme.muted);
        ui.painter().galley(pos2(place.left() + 27.0, place.center().y) - mark.size() / 2.0, mark, theme.muted);
        ui.painter().hline(place.x_range(), place.bottom(), Theme::hairline(theme.border));
        let inside = Rect::from_min_max(pos2(place.left() + 44.0, place.top() + 16.0), place.max - vec2(18.0, 12.0));
        let edit = TextEdit::singleline(&mut self.written).id(Id::unique("palette field")).frame(Frame::NONE);
        let edit = edit.margin(Margin::ZERO).font(FontId::proportional(TEXT_TITLE)).text_color(theme.foreground);
        let hint = RichText::new(hint).color(theme.suggestion).size(TEXT_TITLE);
        let field = ui.place(inside, edit.hint_text(hint).desired_width(inside.width()));
        if field.changed() {
            self.at = 0;
        }
        if !field.has_focus() {
            field.request_focus();
        }
    }

    fn list(&mut self, ui: &mut Ui, set: &Setter, lines: &[Line], moved: bool) -> Option<usize> {
        let mut pressed = None;
        ScrollArea::vertical().max_height(TALL).show(ui, |ui| {
            Frame::NONE.inner_margin(Margin::symmetric(6, 4)).show(ui, |ui| {
                if lines.is_empty() && !self.written.trim().is_empty() {
                    let place = ui.allocate_response(vec2(WIDE - 12.0, 48.0), Sense::hover()).rect;
                    let said = Theme::text(Face::Text, TEXT_BODY, set.theme.muted);
                    let said = set.line(set.words.say(NOTHING), said, place.width());
                    ui.painter().galley(place.center() - said.size() / 2.0, said, set.theme.muted);
                }
                let mut group = "";
                for (number, line) in lines.iter().enumerate() {
                    if line.group != group {
                        group = line.group;
                        let place = ui.allocate_response(vec2(WIDE - 12.0, GROUP), Sense::hover()).rect;
                        let said = Theme::text(Face::Title, TEXT_META, set.theme.muted);
                        let said = set.line(group, said, place.width());
                        let corner = pos2(place.left() + 12.0, place.center().y - said.size().y / 2.0);
                        ui.painter().galley(corner, said, set.theme.muted);
                    }
                    let place = ui.allocate_response(vec2(WIDE - 12.0, line.height()), Sense::hover()).rect;
                    if number == self.at && moved {
                        ui.scroll_to_rect(place, None);
                    }
                    if ui.is_rect_visible(place) && self.line(ui, set, place, (number, line)) {
                        pressed = Some(number);
                    }
                }
            });
        });
        pressed
    }

    fn line(&mut self, ui: &Ui, set: &Setter, place: Rect, (number, line): (usize, &Line)) -> bool {
        let theme = set.theme;
        let pressed = press(ui, Id::unique(("line", number)), place, line.title, Look::Drawn, theme);
        if !line.about.is_empty() {
            ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(&*line.about));
        }
        if pressed.hovered() && ui.input(|input| input.pointer.is_moving()) {
            self.at = number;
        }
        let ground = if number == self.at { theme.surface_2.blend(theme.accent_soft) } else { theme.surface_2 };
        ui.painter().rect_filled(place, RADIUS_SM, ground);
        let (left, middle) = (place.left(), place.center().y);
        match line.project {
            Some(project) => tile(ui, set, project, pos2(left + 20.0, middle)),
            None => {
                let mark = set.icon(line.mark, 14.0, theme.muted);
                ui.painter().galley(pos2(left + 20.0, middle) - mark.size() / 2.0, mark, theme.muted);
            }
        }
        let end = pos2(place.right() - 18.0, middle);
        if line.on {
            let check = set.icon(icon::CHECK, 15.0, theme.accent_text);
            ui.painter().galley(end - check.size() / 2.0, check, theme.accent_text);
        }
        state::mark(ui, set, line.state, end);
        let marked = line.on || !matches!(line.state, State::Rests | State::New);
        let mut right = if marked { end.x - 14.0 } else { end.x + 6.0 };
        for said in [&*line.last, line.end].into_iter().filter(|said| !said.is_empty()) {
            let said = set.line(said, Theme::text(Face::Text, TEXT_META, theme.muted), 160.0);
            right -= said.size().x;
            ui.painter().galley(pos2(right, middle - said.size().y / 2.0), said, theme.muted);
            right -= 8.0;
        }
        right += 8.0;
        let above = if line.about.is_empty() { middle } else { middle - 9.5 };
        let mut from = left + 38.0;
        for (said, face, size, ink, middle) in [
            (line.title, Face::Text, TEXT_BODY, theme.foreground, above),
            (line.beside, Face::Text, TEXT_META, theme.muted, above),
            (&line.about, Face::Text, TEXT_META, theme.muted, middle + 9.5),
        ] {
            let said = found(set, said, &self.written, (Theme::text(face, size, ink), theme.accent_soft));
            let from_here = if middle == above { from } else { left + 38.0 };
            let half = said.size().y / 2.0;
            from = from_here + said.size().x + 10.0;
            let row = Rect::from_min_max(pos2(from_here, middle - half), pos2(right - 12.0, middle + half));
            if row.width() > 20.0 {
                cut::line(ui, said, row, ground);
            }
        }
        pressed.clicked()
    }
}

/// A line whose parts that were looked for have a ground of their own.
fn found(set: &Setter, text: &str, written: &str, (format, ground): (TextFormat, Color32)) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    let words: Vec<_> = written.split_whitespace().map(str::to_lowercase).collect();
    let (low, mut at) = (text.to_lowercase(), 0);
    // A letter whose small one has another length would move the places.
    while at < text.len() && low.len() == text.len() {
        let next = words.iter().filter_map(|word| Some((at + low.get(at..)?.find(&**word)?, word.len())));
        let Some((from, long)) = next.min_by_key(|(from, long)| (*from, std::cmp::Reverse(*long))) else {
            break;
        };
        let (Some(before), Some(word)) = (text.get(at..from), text.get(from..from + long)) else {
            break;
        };
        job.append(before, 0.0, format.clone());
        job.append(word, 0.0, TextFormat { background: ground, ..format.clone() });
        at = from + long;
    }
    job.append(text.get(at..).unwrap_or_default(), 0.0, format);
    set.job(job)
}

/// The keys that work here.
fn foot(ui: &mut Ui, set: &Setter) {
    let (theme, words) = (set.theme, set.words);
    let place = ui.allocate_response(vec2(WIDE, FOOT), Sense::hover()).rect;
    ui.painter().hline(place.x_range(), place.top(), Theme::hairline(theme.border));
    let mut left = place.left() + 18.0;
    let up = icon::ARROW_UP.to_string();
    let down = icon::ARROW_DOWN.to_string();
    for (keys, does) in [
        (&[&*up, &*down][..], words.say(MOVE_ON)),
        (&[words.say(ENTER)][..], words.say(OPEN)),
        (&[words.say(ESCAPE)][..], words.say(CLOSE)),
    ] {
        for key in keys {
            let face = if key.starts_with([icon::ARROW_UP, icon::ARROW_DOWN]) { Face::Icon } else { Face::Text };
            let said = set.line(*key, Theme::text(face, 12.5, theme.foreground), f32::INFINITY);
            let size = vec2(said.size().x + 11.0, 19.0);
            let key = Rect::from_min_size(pos2(left, place.center().y - 9.5), size);
            ui.painter().rect(key, 5, Color32::TRANSPARENT, Theme::hairline(theme.edge), StrokeKind::Inside);
            ui.painter().galley(key.center() - said.size() / 2.0, said, theme.foreground);
            left = key.right() + 4.0;
        }
        let said = set.line(does, Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let width = said.size().x;
        ui.painter().galley(pos2(left, place.center().y - said.size().y / 2.0), said, theme.muted);
        left += width + 16.0;
    }
}

/// Whether a text has every word that is written.
pub fn answers(text: &str, written: &str) -> bool {
    let text = text.to_lowercase();
    written.split_whitespace().all(|word| text.contains(&word.to_lowercase()))
}
