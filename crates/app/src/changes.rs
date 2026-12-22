//! What the agent changed in its files, beside the conversation: a card for each file, read once it comes in view.

use crate::{
    app::Order,
    diff::{self, Side},
    link::Link,
    sheet::{Look, Setter, Sheet, icon_button, meta},
    store::News,
    theme::{Face, RADIUS_LG, TEXT_TITLE, Theme, icon},
};
use api::{
    ThreadId,
    files::{ChangeDiff, FileParams, ListChanged},
    git::{GitChange, GitDiff},
    steps::Deed,
    threads::ThreadParams,
};
use egui::{Align2, Color32, Id, Rect, ScrollArea, StrokeKind, Ui, UiBuilder, pos2, vec2};

const WIDTH: f32 = 460.0;
/// The narrowest a conversation is beside it.
const BESIDE: f32 = 380.0;
const GAP: f32 = 8.0;
const HEAD: f32 = 52.0;
const NAME: f32 = 38.0;
/// So many lines of a file show until a person wants all of them.
const GLANCE: usize = 4;

#[derive(Default)]
pub struct Changes {
    /// The conversation it is open on.
    pub thread: Option<ThreadId>,
    files: Vec<File>,
}

struct File {
    change: GitChange,
    diff: Option<GitDiff>,
    asked: bool,
    whole: bool,
    /// For which theme it was laid out, dark or not.
    sheet: Option<(bool, Sheet)>,
}

/// The right side of a page, or all of one that has no room for two.
pub fn place(page: Rect) -> Rect {
    if page.width() < WIDTH + BESIDE { page } else { page.with_min_x(page.right() - WIDTH) }
}

impl Changes {
    pub fn of(thread: Option<ThreadId>) -> Self {
        Self { thread, files: Vec::new() }
    }

    pub fn ask(&self, link: &Link) {
        let Some(thread_id) = self.thread else { return };
        link.ask::<ListChanged>(ThreadParams { thread_id }, move |answer| {
            News::or_refused(answer, |changed| News::Changed(thread_id, changed.changes))
        });
    }

    pub fn came(&mut self, changes: Vec<GitChange>) {
        let file = |change| File { change, diff: None, asked: false, whole: false, sheet: None };
        self.files = changes.into_iter().map(file).collect();
    }

    pub fn read(&mut self, diff: GitDiff) {
        if let Some(file) = self.files.iter_mut().find(|file| file.change.path == diff.path) {
            (file.diff, file.sheet) = (Some(diff), None);
        }
    }

    /// Shows all the lines of a file, or a few.
    pub fn whole(&mut self, file: usize) {
        if let Some(file) = self.files.get_mut(file) {
            (file.whole, file.sheet) = (!file.whole, None);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, set: &Setter, link: &Link, place: Rect, orders: &mut Vec<Order>) {
        let (Some(thread_id), theme) = (self.thread, set.theme) else { return };
        ui.painter().rect_filled(place, RADIUS_LG, theme.background);
        ui.painter().rect_stroke(place, RADIUS_LG, Theme::hairline(theme.frame_edge), StrokeKind::Inside);
        let middle = place.top() + HEAD / 2.0;
        let title = Theme::text(Face::Title, TEXT_TITLE, theme.foreground);
        let title = set.line(set.words.deeds(Deed::Edit, self.files.len()), title, f32::INFINITY);
        let all = self.files.iter().map(File::changed).fold((0, 0), |sum, file| (sum.0 + file.0, sum.1 + file.1));
        let mut left = place.left() + 18.0;
        for galley in [title, diff::tally(set, all)] {
            let top = middle - galley.size().y / 2.0;
            ui.painter().galley(pos2(left, top), galley.clone(), Color32::PLACEHOLDER);
            left += galley.size().x + 12.0;
        }
        if icon_button(ui, set, pos2(place.right() - 26.0, middle), icon::CLOSE, 16.0, set.words.dismiss, true) {
            orders.push(Order::Changes);
        }
        let inside = Rect::from_min_max(pos2(place.left() + 10.0, place.top() + HEAD), place.max - vec2(10.0, 1.0));
        ui.scope_builder(UiBuilder::new().max_rect(inside).id_salt("changes"), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for (index, file) in self.files.iter_mut().enumerate() {
                    file.show(ui, set, index, orders);
                    if !file.asked && ui.is_rect_visible(ui.min_rect()) {
                        file.asked = true;
                        let asked = FileParams { thread_id, path: file.change.path.clone() };
                        link.ask::<ChangeDiff>(asked, move |answer| {
                            News::or_refused(answer, |diff| News::Diff(thread_id, Box::new(diff.diff)))
                        });
                    }
                }
            });
        });
    }
}

impl File {
    fn changed(&self) -> (usize, usize) {
        let (come, gone) = (self.change.additions.unwrap_or_default(), self.change.deletions.unwrap_or_default());
        (come as usize, gone as usize)
    }

    fn show(&mut self, ui: &mut Ui, set: &Setter, index: usize, orders: &mut Vec<Order>) {
        let dark = ui.visuals().dark_mode;
        if self.sheet.as_ref().is_none_or(|(known, _)| *known != dark) {
            self.sheet = Some((dark, self.lay(set, index, ui.available_width())));
        }
        let Some((_, sheet)) = &self.sheet else { return };
        let (_, place) = ui.allocate_space(sheet.size + vec2(0.0, GAP));
        if ui.is_rect_visible(place) {
            sheet.draw(ui, Id::unique(("changed", index)), place.min, orders);
        }
    }

    fn lay(&self, set: &Setter, index: usize, width: f32) -> Sheet {
        let theme = set.theme;
        let mut body = Sheet::default();
        let lines = self.diff.as_ref().map(|diff| {
            diff::lines(diff.old_text.as_deref().unwrap_or_default(), diff.new_text.as_deref().unwrap_or_default())
        });
        let lines: Vec<(Side, &str)> = lines.unwrap_or_default();
        // One or two more than a glance are not worth a click.
        let shown = if self.whole || lines.len() <= GLANCE + 2 { lines.len() } else { GLANCE };
        if shown > 0 {
            body.place(&diff::sheet(set, &lines[..shown], width, 0), vec2(0.0, NAME));
        } else if self.diff.as_ref().is_some_and(|diff| diff.binary) {
            body.mark(Align2::LEFT_TOP, pos2(12.0, NAME), meta(set, set.words.binary, theme.suggestion));
        }
        body.size.y = body.size.y.max(NAME);
        if lines.len() > GLANCE + 2 {
            let (name, sign) = if self.whole {
                (set.words.fold.to_string(), icon::CHEVRON_UP)
            } else {
                (set.words.more_lines(lines.len() - shown), icon::CHEVRON_DOWN)
            };
            let row = Rect::from_min_size(pos2(0.0, body.size.y), vec2(width, 30.0));
            body.press(row, name.clone(), Look::Bare, Order::WholeFile(index));
            body.mark(Align2::CENTER_CENTER, pos2(19.0, row.center().y), set.icon(sign, 14.0, theme.suggestion));
            body.mark(Align2::LEFT_CENTER, pos2(34.0, row.center().y), meta(set, name, theme.suggestion));
        } else {
            body.size.y += 6.0;
        }
        let mut sheet = Sheet::default();
        sheet.fill(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, body.size.y)), 10, theme.card, Color32::TRANSPARENT);
        let changed = diff::tally(set, self.changed());
        let name = Theme::text(Face::Mono, diff::CODE, theme.foreground);
        let name = set.line(&self.change.path, name, width - changed.size().x - 36.0);
        sheet.mark(Align2::LEFT_CENTER, pos2(12.0, NAME / 2.0), name);
        sheet.mark(Align2::RIGHT_CENTER, pos2(width - 12.0, NAME / 2.0), changed);
        sheet.place(&body, vec2(0.0, 0.0));
        sheet
    }
}
