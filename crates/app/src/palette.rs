//! The card that comes over the window to find one thing in: a field, and under it what answers what is written there,
//! taken with the arrows and Enter, or with a press.

use crate::{
    app::{Order, Seat},
    card::tile,
    cut,
    order::State,
    phone,
    portraits::Portrait,
    search::Sought,
    sheet::{Look, Setter, press},
    spelling, state,
    texts::{CLOSE, OPEN, RETRY, Text},
    theme::{Face, RADIUS_LG, RADIUS_SM, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::projects::Project;
use egui::{
    Align2, Color32, FontId, Frame, Galley, Id, Key, Margin, Modal, Modifiers, Rect, RichText, Role, ScrollArea, Sense,
    StrokeKind, TextEdit, TextFormat, Ui, WidgetInfo, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use std::sync::Arc;

const MOVE_ON: Text = Text("Move", "Naviguer");
const ENTER: Text = Text("Enter", "Entrée");
const ESCAPE: Text = Text("Esc", "Échap");
const RESULTS: Text = Text("Back to results", "Retour aux résultats");
const SHORT: Text = Text("Search all", "Tout rechercher");
const NOTHING: Text = Text("Nothing matches.", "Rien ne correspond.");
const MORE: [Text; 2] = [Text("1 more", "1 de plus"), Text("{} more", "{} de plus")];
const TYPE: Text = Text("Type a name to find the others", "Tapez un nom pour trouver les autres");
const WIDE: f32 = 558.0;
/// The air beside it in a window with no room for that, and under it on a phone.
const AIR: f32 = 16.0;
const HEAD: f32 = 52.0;
const TALL: f32 = 428.0;
/// How far under the top of the window it is.
const TOP: f32 = 120.0;
const FOOT: f32 = 38.0;
const GROUP: f32 = 32.0;
/// How many lines a page goes over.
const PAGE: usize = 8;

#[derive(Default)]
pub struct Palette {
    pub written: String,
    /// The one place that is looked in, when it is not everywhere.
    pub within: Option<String>,
    /// What could not be looked through, and whether a person can have it tried again.
    pub missed: Option<(String, bool)>,
    /// They did.
    pub again: bool,
    /// The line that is taken with Enter, and which it is once the person moved: others may come before it meanwhile.
    at: usize,
    chosen: Option<Id>,
    /// Nothing answers to what is written.
    none: bool,
    /// The pictures of mochis that are still to be asked for.
    asks: Vec<(Seat, String)>,
    /// How wide it is, and whether it is for a finger: taller lines, no keys to name, a cross to close it.
    wide: f32,
    phone: bool,
}

/// One thing to take, and what it gives.
pub struct Line<'a> {
    /// What it is one of. Lines of the same group follow each other under its name.
    pub group: &'a str,
    /// How many of its group are left out, said by its first line.
    pub more: usize,
    /// What Enter does with it.
    pub goes: Text,
    /// The project whose tile it has, or none for what has a mark.
    pub project: Option<&'a Project>,
    pub mark: char,
    /// The ground and the accent of a palette, in the place of a mark.
    pub sample: Option<[Color32; 2]>,
    /// The mochi that it is, in the same place.
    pub face: Option<(Seat, &'a Portrait)>,
    pub title: &'a str,
    /// After the title, as long as there is room.
    pub beside: &'a str,
    /// Under the title.
    pub about: String,
    pub end: &'a str,
    /// The machine it is on, by its sign and its name, when that is to be said.
    pub machine: Option<(char, &'a str)>,
    /// When it was last spoken in, or the keys that do the same.
    pub last: String,
    /// It is the keys.
    pub keys: bool,
    pub state: State,
    /// It is what the person has now.
    pub on: bool,
    /// It is always there, whatever is written, and answers nothing.
    pub apart: bool,
    pub order: Order,
}

impl Default for Line<'_> {
    fn default() -> Self {
        Self {
            group: "",
            more: 0,
            goes: OPEN,
            project: None,
            mark: icon::FOLDER_PLUS,
            sample: None,
            face: None,
            title: "",
            beside: "",
            about: String::new(),
            end: "",
            machine: None,
            last: String::new(),
            keys: false,
            state: State::Rests,
            on: false,
            apart: false,
            order: Order::Back,
        }
    }
}

impl Line<'_> {
    /// Which it is, wherever it stands and whatever it is among.
    fn id(&self) -> Id {
        Id::unique(("line", self.title, format!("{:?}", self.order)))
    }

    fn height(&self, phone: bool) -> f32 {
        match (self.about.is_empty(), phone) {
            (true, false) => 32.0,
            (true, true) => 44.0,
            (false, false) => 48.0,
            (false, true) => 56.0,
        }
    }
}

impl Palette {
    /// Looks for something else, from the first line.
    pub fn begin(&mut self, written: String) {
        (self.written, self.at, self.chosen) = (written, 0, None);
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
        let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, TOP));
        let window = ui.ctx().content_rect().size();
        self.phone = phone::is_on(ui.ctx());
        self.wide = WIDE.min(window.x - 2.0 * AIR - 2.0);
        let mut closes = false;
        let shown = Modal::new(id).area(area).frame(frame).show(ui.ctx(), |ui| {
            let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            let (up, down, enter) = (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter));
            let (over, under) = (key(Key::PageUp), key(Key::PageDown));
            let (first, last) = (key(Key::Home), key(Key::End));
            closes = self.field(ui, set, hint, orders);
            let mut lines = find(self.written.trim());
            // What the person has now is where they begin.
            let now = lines.iter().find(|line| line.on).filter(|_| self.chosen.is_none() && self.written.is_empty());
            let begins = now.map(|line| self.chosen = Some(line.id())).is_some();
            self.at = self.place(&lines);
            // With no answer there is nothing to go to, nor for Enter to take.
            self.none = lines.iter().all(|line| line.apart) && !self.written.trim().is_empty();
            let moved = up || down || over || under || first || last;
            if moved {
                let count = lines.len().max(1);
                self.at = if up || down {
                    (self.at + if up { count - 1 } else { 1 }) % count
                } else if over || first {
                    self.at.saturating_sub(if over { PAGE } else { count })
                } else {
                    (self.at + if under { PAGE } else { count }).min(count - 1)
                };
                self.chosen = lines.get(self.at).map(Line::id);
            }
            let lines_under = [self.missed.is_some(), !self.phone].map(|is_there| if is_there { FOOT } else { 0.0 });
            let tall = (window.y - TOP - HEAD - AIR - lines_under.iter().sum::<f32>()).max(2.0 * GROUP);
            let tall = if self.phone { tall } else { tall.min(TALL) };
            let pressed = self.list(ui, set, &lines, (tall, moved || begins));
            if let Some((said, again)) = &self.missed {
                self.again = missed(ui, set, self.wide, (said, *again));
            }
            if !self.phone {
                foot(ui, set, self.wide, lines.get(self.at).filter(|_| !self.none).map_or(OPEN, |line| line.goes));
            }
            let taken = pressed.or((enter && !self.none).then_some(self.at)).filter(|at| *at < lines.len());
            taken.map(|at| orders.push(lines.swap_remove(at).order)).is_some()
        });
        orders.extend(self.asks.drain(..).map(|(seat, name)| Order::Portrait(name).on(seat)));
        !(shown.inner || closes || shown.should_close())
    }

    /// Where the line that was chosen is now. The first is taken while none is, or when it is gone.
    fn place(&self, lines: &[Line]) -> usize {
        let Some(chosen) = self.chosen else { return 0 };
        let is_there = |line: &Line| line.id() == chosen;
        if lines.get(self.at).is_some_and(is_there) {
            return self.at;
        }
        lines.iter().position(is_there).unwrap_or(0)
    }

    fn field(&mut self, ui: &mut Ui, set: &Setter, hint: &str, orders: &mut Vec<Order>) -> bool {
        let theme = set.theme;
        let place = ui.allocate_response(vec2(self.wide, HEAD), Sense::hover()).rect;
        let mark = if self.within.is_some() { icon::ARROW_LEFT } else { icon::SEARCH };
        let mark = set.icon(mark, 16.0, theme.muted);
        let mut left = place.left() + 44.0;
        if let Some(name) = &self.within {
            let name = set.line(name, Theme::text(Face::Text, TEXT_BODY, theme.foreground), 180.0);
            let back = Rect::from_min_size(place.min + vec2(12.0, 10.0), vec2(name.size().x + 42.0, HEAD - 20.0));
            let (said, id) = (set.words.say(RESULTS), Id::unique("palette back"));
            if press(ui, id, back, said, Look::Outline, theme).on_hover_text(said).clicked() {
                orders.push(Order::Seek(Sought::Conversation));
            }
            ui.painter().galley(pos2(left, back.center().y - name.size().y / 2.0), name, theme.foreground);
            left = back.right() + 12.0;
        }
        ui.painter().galley(pos2(place.left() + 27.0, place.center().y) - mark.size() / 2.0, mark, theme.muted);
        ui.painter().hline(place.x_range(), place.bottom(), Theme::hairline(theme.border));
        let mut inside = Rect::from_min_max(pos2(left, place.top() + 16.0), place.max - vec2(18.0, 12.0));
        let mut closes = false;
        if self.phone {
            let middle = pos2(place.right() - 46.0, place.center().y);
            closes = phone::button(ui, set, "palette close", middle, (icon::CLOSE, set.words.say(CLOSE))).clicked();
            inside.max.x = middle.x - 22.0;
        }
        // The whole of it has no room there, and is still what the field is called.
        let whole = hint;
        let hint = if self.phone && self.within.is_none() { set.words.say(SHORT) } else { hint };
        let edit = TextEdit::singleline(&mut self.written).id(Id::unique("palette field")).frame(Frame::NONE);
        let edit = edit.margin(Margin::ZERO).font(FontId::proportional(TEXT_TITLE)).text_color(theme.foreground);
        let hint = RichText::new(hint).color(theme.suggestion).size(TEXT_TITLE);
        let field = ui.place(inside, edit.hint_text(hint).desired_width(inside.width()));
        if field.changed() {
            self.chosen = None;
        }
        if !field.has_focus() {
            field.request_focus();
        }
        if self.phone {
            ui.ctx().accesskit_node_builder(field.id, |node| node.set_label(whole));
        }
        closes
    }

    fn list(&mut self, ui: &mut Ui, set: &Setter, lines: &[Line], (tall, moved): (f32, bool)) -> Option<usize> {
        let mut pressed = None;
        let wide = self.wide - 12.0;
        ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
            Frame::NONE.inner_margin(Margin::symmetric(6, 4)).show(ui, |ui| {
                if self.none {
                    let place = ui.allocate_response(vec2(wide, 48.0), Sense::hover()).rect;
                    let said = Theme::text(Face::Text, TEXT_BODY, set.theme.muted);
                    let said = set.line(set.words.say(NOTHING), said, place.width());
                    ui.painter().galley(place.center() - said.size() / 2.0, said, set.theme.muted);
                }
                let mut group = "";
                for (number, line) in lines.iter().enumerate() {
                    if line.group != group {
                        group = line.group;
                        let tall = if group.is_empty() { 9.0 } else { GROUP };
                        let place = ui.allocate_response(vec2(wide, tall), Sense::hover()).rect;
                        if group.is_empty() {
                            let line = Theme::hairline(set.theme.border);
                            ui.painter().hline(place.x_range(), place.center().y, line);
                        }
                        let said = Theme::text(Face::Title, TEXT_META, set.theme.muted);
                        let said = set.line(group, said, place.width());
                        let corner = pos2(place.left() + 12.0, place.center().y - said.size().y / 2.0);
                        let right = corner.x + said.size().x;
                        ui.painter().galley(corner, said, set.theme.muted);
                        self.beside(ui, set, place.with_min_x(right + 8.0), line);
                    }
                    let place = ui.allocate_response(vec2(wide, line.height(self.phone)), Sense::hover()).rect;
                    if number == self.at && moved && !self.none {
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

    /// Beside the name of a group: how many are left out, and what comes of taking one once something is written. A line
    /// that opens another list than this one says so by itself.
    fn beside(&self, ui: &Ui, set: &Setter, place: Rect, line: &Line) {
        let ink = set.theme.muted;
        let format = Theme::text(Face::Text, TEXT_META, ink);
        if line.more > 0 {
            let more = set.words.fill(MORE[usize::from(line.more > 1)], line.more);
            let said = set.line(&*more, format.clone(), place.width());
            let at = Rect::from_min_size(pos2(place.left(), place.center().y - said.size().y / 2.0), said.size());
            let held = ui.interact(at, Id::unique(("palette more", line.group)), Sense::hover());
            held.widget_info(|| WidgetInfo::labeled(Role::Label, true, &more));
            held.on_hover_text(set.words.say(TYPE));
            ui.painter().galley(at.min, said, ink);
        }
        if !self.written.trim().is_empty() && !line.group.is_empty() {
            let said = set.line(set.words.say(line.goes), format, place.width());
            ui.painter().galley(
                pos2(place.right() - 12.0, place.center().y) - vec2(said.size().x, said.size().y / 2.0),
                said,
                ink,
            );
        }
    }

    fn line(&mut self, ui: &Ui, set: &Setter, place: Rect, (number, line): (usize, &Line)) -> bool {
        let theme = set.theme;
        let pressed = press(ui, line.id(), place, line.title, Look::Drawn, theme);
        let machine = line.machine.map_or("", |(_, name)| name);
        let about = [&*line.about, machine].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        if !about.is_empty() {
            ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(&*about));
        }
        if pressed.hovered() && ui.input(|input| input.pointer.is_moving()) {
            (self.at, self.chosen) = (number, Some(pressed.id));
        }
        let ground =
            if number == self.at && !self.none { theme.overlay().blend(theme.accent_soft) } else { theme.overlay() };
        ui.painter().rect_filled(place, RADIUS_SM, ground);
        let (left, middle) = (place.left(), place.center().y);
        let sign = pos2(left + 20.0, middle);
        match (line.project, line.sample) {
            _ if let Some((seat, face)) = line.face => {
                self.asks.extend(face.sized(ui, sign, 9.0, true).map(|name| (seat, name)));
            }
            (Some(project), _) => tile(ui, set, project, sign),
            (None, Some([ground, accent])) => {
                ui.painter().circle(sign, 8.0, ground, Theme::hairline(theme.edge));
                ui.painter().circle_filled(sign, 3.5, accent);
            }
            (None, None) => {
                let mark = set.icon(line.mark, 14.0, theme.muted);
                ui.painter().galley(sign - mark.size() / 2.0, mark, theme.muted);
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
        let format = Theme::text(Face::Text, TEXT_META, theme.muted);
        let last = Some(&line.last).filter(|last| !last.is_empty() && !(line.keys && self.phone));
        let last = last.map(|last| set.line(last, format.clone(), 160.0));
        let looked = (&*self.written, theme.accent_soft);
        let end = Some(line.end).filter(|end| !end.is_empty()).map(|end| found(set, end, looked, format, 160.0));
        if let Some(said) = last.as_ref().filter(|_| line.keys) {
            let cap =
                Rect::from_center_size(pos2(right - said.size().x / 2.0 - 5.0, middle), said.size() + vec2(10.0, 3.0));
            ui.painter().rect_stroke(cap, 5, Theme::hairline(theme.edge), StrokeKind::Inside);
            right -= 5.0;
        }
        for said in last.into_iter().chain(end) {
            right -= said.size().x;
            ui.painter().galley(pos2(right, middle - said.size().y / 2.0), said, theme.muted);
            right -= 8.0;
        }
        if let Some((sign, name)) = line.machine {
            let said = found(set, name, looked, Theme::text(Face::Text, TEXT_META, theme.muted), 120.0);
            let sign = set.icon(sign, 13.0, theme.muted);
            right -= said.size().x;
            ui.painter().galley(pos2(right, middle - said.size().y / 2.0), said, theme.muted);
            right -= 17.0;
            ui.painter().galley(pos2(right, middle - sign.size().y / 2.0), sign, theme.muted);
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
            let said = found(set, said, looked, Theme::text(face, size, ink), f32::INFINITY);
            let from_here = if middle == above { from } else { left + 38.0 };
            let half = said.size().y / 2.0;
            from = from_here + said.size().x + 10.0;
            let row = Rect::from_min_max(pos2(from_here, middle - half), pos2(right - 12.0, middle + half));
            if row.width() > 20.0 {
                cut::line(ui, said, row);
            }
        }
        pressed.clicked()
    }
}

/// A line whose parts that were looked for have a ground of their own.
fn found(set: &Setter, text: &str, looked: (&str, Color32), format: TextFormat, wide: f32) -> Arc<Galley> {
    let (written, background) = looked;
    let (mut job, mut at) = (LayoutJob::default(), 0);
    for place in spelling::places(text, written) {
        job.append(&text[at..place.start], 0.0, format.clone());
        job.append(&text[place.clone()], 0.0, TextFormat { background, ..format.clone() });
        at = place.end;
    }
    job.append(&text[at..], 0.0, format);
    job.wrap = TextWrapping::truncate_at_width(wide);
    set.job(job)
}

/// What could not be looked through. Says whether a person wants it tried again.
fn missed(ui: &mut Ui, set: &Setter, wide: f32, (said, again): (&str, bool)) -> bool {
    let theme = set.theme;
    let place = ui.allocate_response(vec2(wide, FOOT), Sense::hover()).rect;
    ui.painter().hline(place.x_range(), place.top(), Theme::hairline(theme.border));
    let (mut right, middle) = (place.right() - 18.0, place.center().y);
    let mut pressed = false;
    if again {
        let does = set.line(set.words.say(RETRY), Theme::text(Face::Text, TEXT_META, theme.foreground), 160.0);
        let button = vec2(does.size().x + 20.0, 26.0);
        let button = Rect::from_min_size(pos2(right - button.x, middle - 13.0), button);
        pressed = press(ui, Id::unique("palette again"), button, set.words.say(RETRY), Look::Outline, theme).clicked();
        ui.painter().galley(button.center() - does.size() / 2.0, does, theme.foreground);
        right = button.left() - 12.0;
    }
    let line = set.line(said, Theme::text(Face::Text, TEXT_META, theme.muted), right - place.left() - 18.0);
    let at = pos2(place.left() + 18.0, middle - line.size().y / 2.0);
    let heard = ui.interact(Rect::from_min_size(at, line.size()), Id::unique("palette missed"), Sense::hover());
    heard.widget_info(|| WidgetInfo::labeled(Role::Status, true, said));
    heard.on_hover_text(said);
    ui.painter().galley(at, line, theme.muted);
    pressed
}

/// The keys that work here.
fn foot(ui: &mut Ui, set: &Setter, wide: f32, goes: Text) {
    let (theme, words) = (set.theme, set.words);
    let place = ui.allocate_response(vec2(wide, FOOT), Sense::hover()).rect;
    ui.painter().hline(place.x_range(), place.top(), Theme::hairline(theme.border));
    let mut left = place.left() + 18.0;
    let up = icon::ARROW_UP.to_string();
    let down = icon::ARROW_DOWN.to_string();
    for (keys, does) in [
        (&[&*up, &*down][..], words.say(MOVE_ON)),
        (&[words.say(ENTER)][..], words.say(goes)),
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
        let read = Rect::from_min_size(pos2(left, place.center().y - said.size().y / 2.0), said.size());
        let read = ui.interact(read, Id::unique(("palette foot", does)), Sense::hover());
        read.widget_info(|| WidgetInfo::labeled(Role::Label, true, does));
        ui.painter().galley(pos2(left, place.center().y - said.size().y / 2.0), said, theme.muted);
        left += width + 16.0;
    }
}
