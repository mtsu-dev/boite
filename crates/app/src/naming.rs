//! Giving a name to a conversation or to a project, where the name is.

use crate::{
    app::Order,
    mochis::head,
    sheet::Setter,
    store::News,
    theme::{RADIUS_SM, Theme},
};
use api::{
    MochiId, ProjectId, ThreadId,
    projects::{AddCategory, AddCategoryParams, Rename, RenameCategory, RenameCategoryParams, RenameParams},
    threads::{Update, UpdateParams},
};
use egui::{
    FontId, Frame, Id, Key, Margin, Rect, StrokeKind, TextEdit, Ui, text::CCursorRange, text_edit::TextEditState, vec2,
};
use serde_json::json;

/// What is named, by where its name is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    Row(ThreadId),
    Title(ThreadId),
    Project(ProjectId),
    /// By what the core calls it.
    Category(String),
    /// One that is made to put this project in.
    NewCategory(ProjectId),
    /// A mochi over its conversation, as it was read.
    Mochi(MochiId, u64),
}

pub struct Naming {
    pub what: Named,
    pub text: String,
    begun: bool,
}

impl Naming {
    pub fn of(what: Named, name: String) -> Self {
        Self { what, text: name, begun: false }
    }

    /// The field in the place of the name. Enter keeps what was written, Escape and leaving do not. Says when it is over.
    pub fn field(&mut self, ui: &mut Ui, set: &Setter, place: Rect, font: FontId, orders: &mut Vec<Order>) -> bool {
        let id = Id::unique("name");
        let (theme, ground) = (set.theme, place.expand2(vec2(6.0, 3.0)));
        ui.painter().rect(
            ground,
            RADIUS_SM,
            theme.background,
            Theme::hairline(theme.background.blend(theme.edge)),
            StrokeKind::Inside,
        );
        let edit = TextEdit::singleline(&mut self.text)
            .id(id)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(font)
            .align(egui::Align2::LEFT_CENTER);
        let field =
            ui.place(place, edit.text_color(theme.foreground).min_size(place.size()).desired_width(place.width()));
        if !self.begun {
            self.begun = true;
            field.request_focus();
            let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let end = egui::text::CCursor::new(self.text.chars().count());
            state.cursor.set_char_range(Some(CCursorRange::two(egui::text::CCursor::new(0), end)));
            state.store(ui.ctx(), id);
            return false;
        }
        if !field.lost_focus() {
            return false;
        }
        let name = self.text.trim();
        if ui.input(|input| input.key_pressed(Key::Enter)) && !name.is_empty() {
            orders.push(self.what.called(name.to_string()));
        }
        true
    }
}

impl Named {
    fn called(&self, name: String) -> Order {
        match self {
            &Self::Row(thread_id) | &Self::Title(thread_id) => {
                Order::tell::<Update>(UpdateParams { title: Some(name), ..same(thread_id) })
            }
            &Self::Project(project_id) => Order::tell::<Rename>(RenameParams { project_id, name }),
            Self::Category(id) => Order::tell::<RenameCategory>(RenameCategoryParams { category_id: id.clone(), name }),
            &Self::NewCategory(project) => {
                Order::ask::<AddCategory>(AddCategoryParams { name }, move |made| News::Sorted(project, made.id))
            }
            &Self::Mochi(id, revision) => head::change(id, revision, json!({ "name": name })),
        }
    }
}

/// The change of a conversation that changes nothing yet.
pub fn same(thread_id: ThreadId) -> UpdateParams {
    UpdateParams {
        thread_id,
        title: None,
        account_id: None,
        expected_selection_version: None,
        model: None,
        effort: None,
        speed: None,
        permission_mode: None,
        require_saved_session: false,
    }
}
