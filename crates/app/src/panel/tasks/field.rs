//! The field that adds a task to the project, among its rows.

use super::{ADDS, Tasks, kept};
use crate::{
    app::{Order, View},
    panel::{Wish, page},
    sheet::icon_button,
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_META, Theme, icon},
    words::Words,
};
use api::ThreadId;
use egui::{Id, Rect, Role, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};

const ADD_TASK: Text = Text("Add a todo", "Ajouter une tâche");
const TOO_LONG: Text = Text(
    "A task holds at most {} characters, and this one has {count}. Shorten it to add it.",
    "Une tâche compte au plus {} caractères, et celle-ci en a {count}. Raccourcissez-la pour l'ajouter.",
);

/// The longest task, as the core counts it.
const LONGEST: usize = 2000;
/// Where it is among the rows, and how tall it is with what is around it.
pub(super) const ROW: &str = "//field";
const TALL: f32 = 42.0;

impl Tasks {
    /// How tall its row is, with why what is written cannot be added.
    pub(super) fn under(&mut self, view: &View, thread: ThreadId, wide: f32) -> f32 {
        self.written.get_or_insert_with(|| view.store.aside.get(&kept(thread)));
        let under = self.why(view.set.words).map_or(0.0, |problem| {
            let said = Theme::text(Face::Text, TEXT_META, view.set.theme.danger);
            view.set.text(problem, said, wide - 24.0).size().y + 8.0
        });
        if under != self.said {
            (self.said, self.revision) = (under, self.revision + 1);
        }
        TALL + under
    }

    /// Draws it over its row, when that is in view.
    pub(super) fn adds_one(&mut self, ui: &mut Ui, view: &View, list: Rect, thread: ThreadId, orders: &mut Vec<Order>) {
        if let Some((top, _)) = self.page.place(ROW).filter(|(top, tall)| top + tall > 0.0 && *top < list.height()) {
            let place = Rect::from_min_size(list.min + vec2(12.0, top + 2.0), vec2(list.width() - 24.0, 34.0));
            ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
                ui.set_clip_rect(list.intersect(ui.clip_rect()));
                self.field(ui, view, place, thread, orders);
            });
        }
    }

    /// Why what is written cannot be added.
    pub(super) fn why(&self, words: &Words) -> Option<String> {
        let count = self.written.as_deref().unwrap_or_default().trim().chars().count();
        let long = || words.fill(TOO_LONG, LONGEST).replace("{count}", &count.to_string());
        if count > LONGEST { Some(long()) } else { self.refused.clone() }
    }

    /// The field among the rows, with why it cannot go under it.
    pub(super) fn field(&mut self, ui: &mut Ui, view: &View, place: Rect, thread: ThreadId, orders: &mut Vec<Order>) {
        let (set, name) = (view.set, view.set.words.say(ADD_TASK));
        let written = self.written.get_or_insert_default();
        let before = written.clone();
        let line = place.with_max_x(place.right() - 40.0);
        let mut adds = page::line(ui, set, line, name, written);
        let is_any = !written.trim().is_empty();
        let square = Rect::from_min_max(pos2(place.right() - 34.0, place.top()), place.max);
        ui.painter().rect_stroke(square, RADIUS_MD, Theme::hairline(set.theme.border), StrokeKind::Inside);
        adds |= icon_button(ui, set, square.center(), icon::PLUS, 15.0, name, is_any);
        if *written != before {
            self.refused = None;
        }
        view.store.aside.put(kept(thread), self.written.as_deref().unwrap_or_default());
        let problem = self.why(set.words);
        if let Some(problem) = &problem {
            let ink = set.theme.danger;
            let said = set.text(&**problem, Theme::text(Face::Text, TEXT_META, ink), place.width());
            let read = Rect::from_min_size(place.left_bottom() + vec2(0.0, 6.0), said.size());
            let read = ui.interact(read, Id::unique("why no task"), Sense::hover());
            read.widget_info(|| WidgetInfo::labeled(Role::Label, true, problem));
            ui.painter().galley(read.rect.min, said, ink);
        }
        if adds {
            if problem.is_none() {
                orders.push(Order::Panel(Wish::Flip(ADDS.into())));
            }
            ui.memory_mut(|memory| memory.request_focus(page::field_id(name)));
        }
    }
}
