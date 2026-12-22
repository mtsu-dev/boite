//! The head of a project in the list: its name, how many of its conversations wait, work, are done or archived, and what
//! can be done with it.

use crate::{
    app::{Order, Shown, View},
    cut, menu,
    naming::{Named, Naming},
    order::{Card, State},
    sheet::{Look, Setter, press, spinner},
    theme::{FRAME_GAP, Face, RADIUS_MD, SIDEBAR, TEXT_META, TEXT_TITLE, Theme, icon},
    words::Counted,
};
use api::projects::{ArchiveParams, Project};
use egui::{Color32, Id, Popup, Pos2, Rect, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};

/// What of a project the list shows.
#[derive(Clone, Copy)]
pub struct Open {
    pub folded: bool,
    pub working: bool,
    pub done: bool,
    pub archived: bool,
}

/// What was pressed on a head.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    Name,
    Count(Counted),
}

/// How many conversations of a project count for each pill.
pub struct Counts {
    waiting: usize,
    failed: usize,
    pub working: usize,
    done: usize,
    archived: usize,
}

impl Counts {
    pub fn of(project: &Project, card: &Card, shows_done: bool) -> Self {
        let count = |is: &dyn Fn(State) -> bool| card.rows.iter().filter(|row| is(row.state)).count();
        let done = project.done_threads.unwrap_or_default() as usize;
        Self {
            waiting: count(&|state| state == State::Waits),
            failed: count(&|state| state == State::Failed),
            working: count(&State::is_busy),
            done: if shows_done { 0 } else { done },
            archived: (project.archived_threads.unwrap_or_default() as usize).saturating_sub(done),
        }
    }

    pub fn needs(&self) -> usize {
        self.waiting + self.failed
    }
}

pub fn head(
    ui: &mut Ui,
    view: &View,
    project: &Project,
    (rect, counts, open): (Rect, &Counts, Open),
    naming: &mut Option<Naming>,
    orders: &mut Vec<Order>,
) -> Option<Pressed> {
    let (set, theme, middle) = (view.set, view.set.theme, rect.center().y);
    let id = Id::unique(("project", project.id));
    tile(ui, set, &project.name, pos2(rect.left() + 14.0, middle));
    let left = rect.left() + INSET;
    if let Some(name) = naming.as_mut().filter(|name| name.what == Named::Project(project.id)) {
        let place = Rect::from_min_max(pos2(left, middle - 12.0), pos2(rect.right() - 14.0, middle + 12.0));
        if name.field(ui, set, place, egui::FontId::new(TEXT_TITLE, Face::Title.into()), orders) {
            *naming = None;
        }
        return None;
    }
    let gone = project.missing == Some(true);
    let pressed = press(ui, id, rect, &project.name, Look::Drawn, theme);
    let pressed = if gone { pressed.on_hover_text(set.words.folder_gone) } else { pressed };
    menu::beside(ui, &pressed, |ui| actions(ui, view, project, orders));
    if is_pointed(ui, id, rect) {
        let more = set.words.actions_of(&project.name);
        let more = menu::small(ui, set, id.with("more"), pos2(rect.right() - 20.0, middle), icon::MORE, &more);
        menu::under(&more, |ui| actions(ui, view, project, orders));
    }

    let ink = if gone { theme.suggestion } else { theme.foreground };
    let name = set.line(&project.name, Theme::text(Face::Title, TEXT_TITLE, ink), f32::INFINITY);
    let end = left + name.size().x + 26.0;
    let mut pills = Pills { ui, view, project, right: rect.right() - 36.0, middle, pressed: None };
    pills.show(counts, open, end);
    let (right, pill) = (pills.right, pills.pressed);
    let wide = name.size().x.min(right - 26.0 - left);
    cut::line(ui, name, Rect::from_min_max(pos2(left, rect.top()), pos2(left + wide, rect.bottom())), theme.card);
    let chevron = set.icon(if open.folded { icon::CHEVRON_RIGHT } else { icon::CHEVRON_DOWN }, 16.0, theme.muted);
    ui.painter().galley(pos2(left + wide + 8.0, middle - chevron.size().y / 2.0), chevron, theme.muted);
    pill.map(Pressed::Count).or(pressed.clicked().then_some(Pressed::Name))
}

const INSET: f32 = 31.0;

/// Whether the count of those at work stands in the head without cutting the name of the project. It has a line of its
/// own otherwise.
pub fn has_room(set: &Setter, project: &Project, counts: &Counts) -> bool {
    let wide = |face, size, text: &str| set.line(text, Theme::text(face, size, Color32::WHITE), f32::INFINITY).size().x;
    let pills = [counts.archived, counts.done, counts.working, counts.needs()].into_iter().filter(|count| *count > 0);
    let pills: f32 = pills.map(|count| 29.0 + wide(Face::Text, TEXT_META, &count.to_string())).sum();
    INSET + wide(Face::Title, TEXT_TITLE, &project.name) + 26.0 + pills + 36.0 < SIDEBAR - FRAME_GAP * 2.0
}

/// The counts at the end of a head, drawn from its right to its left.
struct Pills<'a> {
    ui: &'a Ui,
    view: &'a View<'a>,
    project: &'a Project,
    right: f32,
    middle: f32,
    pressed: Option<Counted>,
}

impl Pills<'_> {
    /// The word of those at work goes before the name of the project, which ends at `name`, is cut.
    fn show(&mut self, counts: &Counts, open: Open, name: f32) {
        self.pill(counts.archived, Counted::Archived, open.archived, None);
        self.pill(counts.done, Counted::Done, open.done, None);
        let set = self.view.set;
        if has_room(set, self.project, counts) || counts.needs() == 0 {
            let needs = if counts.needs() > 0 { 32.0 } else { 0.0 };
            let word = self.text(set.words.working_word, Color32::PLACEHOLDER).size().x + 5.0;
            let count = self.text(&counts.working.to_string(), Color32::PLACEHOLDER).size().x;
            let fits = name + 27.0 + word + count + needs < self.right;
            let word = fits.then_some(set.words.working_word);
            self.pill(counts.working, Counted::Working, open.working && !open.folded, word);
        }
        if counts.needs() > 0 {
            self.needs(counts);
        }
    }

    /// How many need the person: the count is no button, since their rows are the first ones.
    fn needs(&mut self, counts: &Counts) {
        let (set, theme) = (self.view.set, self.view.set.theme);
        let waits = counts.waiting > 0;
        let (what, ink) = if waits { (Counted::Waiting, theme.live) } else { (Counted::Failed, theme.danger) };
        let count = set.line(counts.needs().to_string(), Theme::text(Face::Title, TEXT_META, ink), f32::INFINITY);
        let place = pos2(self.right - 4.0 - count.size().x, self.middle - count.size().y / 2.0);
        let tag = Rect::from_min_max(pos2(place.x - 12.0, self.middle - 12.0), pos2(self.right, self.middle + 12.0));
        self.ui.painter().galley(place, count, ink);
        self.ui.painter().circle_filled(pos2(place.x - 8.0, self.middle), 4.0, ink);
        self.right = tag.left() - 4.0;
        let said = set.words.counted(&self.project.name, counts.needs(), what);
        let tag = self.ui.interact(tag, Id::unique(("needs", self.project.id)), Sense::hover());
        tag.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
        tag.on_hover_text(said);
    }

    fn text(&self, text: &str, ink: Color32) -> std::sync::Arc<egui::Galley> {
        self.view.set.line(text, Theme::text(Face::Text, TEXT_META, ink), f32::INFINITY)
    }

    fn pill(&mut self, count: usize, what: Counted, on: bool, word: Option<&str>) {
        if count == 0 {
            return;
        }
        let (set, theme) = (self.view.set, self.view.set.theme);
        let said = set.words.counted(&self.project.name, count, what);
        let ink = if on { theme.foreground } else { theme.muted };
        let (number, word) = (self.text(&count.to_string(), ink), word.map(|word| self.text(word, ink)));
        let named = word.as_ref().map_or(0.0, |word| word.size().x + 5.0);
        let wide = 4.0 + 14.0 + 5.0 + named + number.size().x + 4.0;
        let place = Rect::from_min_size(pos2(self.right - wide, self.middle - 16.0), vec2(wide, 32.0));
        if on {
            self.ui.painter().rect_filled(place, RADIUS_MD, theme.active);
        }
        let pressed = press(self.ui, Id::unique((said.as_str(), self.project.id)), place, &said, Look::Bare, theme);
        self.ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(on));
        if pressed.on_hover_text(&said).clicked() {
            self.pressed = Some(what);
        }
        match what {
            Counted::Working => ring(self.ui, theme, pos2(place.left() + 11.0, self.middle)),
            Counted::Done | Counted::Archived | Counted::Waiting | Counted::Failed => {
                let mark = set.icon(if what == Counted::Done { icon::CHECKS } else { icon::ARCHIVE }, 14.0, ink);
                let at = pos2(place.left() + 4.0, self.middle - mark.size().y / 2.0);
                self.ui.painter().galley(at, mark, ink);
            }
        }
        let mut left = place.left() + 23.0;
        for text in word.into_iter().chain([number]) {
            let next = left + text.size().x + 5.0;
            self.ui.painter().galley(pos2(left, self.middle - text.size().y / 2.0), text, ink);
            left = next;
        }
        self.right = place.left() - 2.0;
    }
}

pub fn ring(ui: &Ui, theme: &Theme, center: Pos2) {
    spinner(ui, center, 4.75, theme.accent_text);
}

/// Under the pointer, or once the keyboard is on the name or on its button.
fn is_pointed(ui: &Ui, id: Id, rect: Rect) -> bool {
    let focused = ui.memory(|memory| memory.focused());
    ui.rect_contains_pointer(rect)
        || focused.is_some_and(|focused| [id, id.with("more")].contains(&focused))
        || Popup::is_id_open(ui.ctx(), id.with("more").with("popup"))
}

fn actions(ui: &mut Ui, view: &View, project: &Project, orders: &mut Vec<Order>) {
    let (set, words) = (view.set, view.set.words);
    if menu::item(ui, set, icon::PLUS, words.new_conversation) {
        orders.push(Order::Show(Shown::Draft(project.id)));
    }
    menu::rule(ui, set);
    if menu::item(ui, set, icon::PENCIL, words.rename) {
        orders.push(Order::Name(Named::Project(project.id), project.name.clone()));
    }
    if menu::item(ui, set, icon::FOLDER, words.copy_path) {
        orders.push(Order::Copy(project.path.clone()));
    }
    menu::rule(ui, set);
    if menu::item(ui, set, icon::ARCHIVE, words.archive_project) {
        orders.push(Order::ArchiveProject(ArchiveParams { project_id: project.id, archived: Some(true) }));
    }
}

/// The letter of a project, where its picture would be.
pub fn tile(ui: &Ui, set: &Setter, name: &str, center: Pos2) {
    let place = Rect::from_center_size(center, Vec2::splat(18.0));
    ui.painter().rect_filled(place, 5, set.theme.surface_3);
    let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    let letter = set.line(letter, Theme::text(Face::Text, 13.0, set.theme.muted), f32::INFINITY);
    ui.painter().galley(center - letter.size() / 2.0, letter, set.theme.muted);
}
