//! Asks for the name of a category: of a new one, made to put a project in, or of one that has a name already.

use super::{
    Sidebar,
    categories::{NEW, RENAME, placed},
};
use crate::{
    app::{Order, Seat, View},
    folders::{HIGH, end, end_id, ends, room, whole},
    form::named,
    naming,
    order::key,
    sheet::Look,
    texts::{CANCEL, CREATE, SAVE, Text},
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, Theme},
};
use api::{
    ProjectId,
    projects::{Category, RenameCategory, RenameCategoryParams},
};
use egui::{
    Align2, Frame, Id, Key, Margin, Rect, Sense, StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo, accesskit::Role, vec2,
};

const NAME: Text = Text("Category name", "Nom de la catégorie");
const WIDE: f32 = 340.0;
const TALL: f32 = 34.0;

#[derive(Clone, Debug)]
enum Asks {
    /// One for this project, on its machine.
    New(Seat, ProjectId),
    /// Another name for this one. Those are the ones that had it when the question came: another window can name or make
    /// one meanwhile.
    Other(String, Vec<(Seat, String)>),
}

#[derive(Clone, Debug)]
pub struct Prompt {
    asks: Asks,
    text: String,
    begun: bool,
}

/// A category that has another name since: what is kept of it goes by its name.
pub(super) struct Renamed {
    was: String,
    now: String,
    /// The new name has it. From then on the person folds and moves it as they like.
    carried: bool,
}

impl Prompt {
    pub fn new(seat: Seat, project: ProjectId) -> Self {
        Self { asks: Asks::New(seat, project), text: String::new(), begun: false }
    }

    pub fn rename(name: &str, own: Vec<(Seat, String)>) -> Self {
        Self { asks: Asks::Other(name.into(), own), text: name.into(), begun: false }
    }

    /// Draws it over the window. Says whether it is over, and with what name.
    fn show(&mut self, ui: &Ui, view: &View) -> Option<Option<String>> {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let (title, does) = match self.asks {
            Asks::New(..) => (NEW, CREATE),
            Asks::Other(..) => (RENAME, SAVE),
        };
        let id = Id::unique("category name");
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.surface_2);
        let shown = whole(ui, id.with("asked"), frame, |ui| {
            let wide = WIDE.min(room(ui.ctx()).x);
            let (places, tall) = ends(set, &[does, CANCEL].map(|name| words.say(name)), wide);
            let area = ui.allocate_response(vec2(wide, 138.0 + tall - HIGH), Sense::hover()).rect;
            let bold = Theme::text(Face::Title, TEXT_BODY + 2.0, theme.foreground);
            let plain = Theme::text(Face::Text, TEXT_META, theme.foreground);
            for (text, look, top) in [(title, bold, 0.0), (NAME, plain, 36.0)] {
                let galley = set.line(words.say(text), look, wide);
                let place = Rect::from_min_size(area.min + vec2(0.0, top), galley.size());
                let read = ui.interact(place, id.with(words.say(text)), Sense::hover());
                read.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.say(text)));
                ui.painter().galley(place.min, galley, theme.foreground);
            }
            let place = Rect::from_min_size(area.min + vec2(0.0, 61.0), vec2(wide, TALL));
            let edge = if ui.memory(|memory| memory.has_focus(id)) { theme.composer_focus } else { theme.edge };
            ui.painter().rect(place, RADIUS_MD, theme.card, Theme::hairline(edge), StrokeKind::Inside);
            let edit = TextEdit::singleline(&mut self.text).id(id).frame(Frame::NONE).margin(Margin::ZERO);
            let edit = edit.text_color(theme.foreground).desired_width(wide - 24.0);
            let inside = place.shrink2(vec2(12.0, 1.0));
            let field = ui.place(inside, edit.min_size(inside.size()).align(Align2::LEFT_CENTER));
            field.widget_info(|| named(words.say(NAME), &self.text));
            let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if !std::mem::replace(&mut self.begun, true) {
                naming::take(ui.ctx(), id, &self.text);
            }
            let name = self.text.trim();
            // Without a name there is nothing to keep yet.
            let mut foot = ui.new_child(UiBuilder::new().max_rect(area));
            if name.is_empty() {
                foot.disable();
                foot.set_opacity(0.5);
            }
            let kept = end(&foot, set, area.right_bottom(), words.say(does), Look::Primary).1;
            let stays = end(ui, set, area.right_bottom() + places[1], words.say(CANCEL), Look::Bare).1;
            // What was written goes nowhere else: the message box behind it waits for a keyboard that nothing has.
            ui.memory_mut(|memory| {
                let own = [id, end_id(words.say(does)), end_id(words.say(CANCEL))];
                if !memory.focused().is_some_and(|focused| own.contains(&focused)) {
                    memory.request_focus(id);
                }
            });
            if stays { Some(None) } else { ((entered || kept) && !name.is_empty()).then(|| Some(name.to_string())) }
        });
        if shown.inner.is_none() && shown.should_close() { Some(None) } else { shown.inner }
    }
}

impl Sidebar {
    /// Asks for the name of a category as long as a person does not say it, and sees to it.
    pub fn asks(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(said) = self.prompt.as_mut().and_then(|prompt| prompt.show(ui, view)) else { return };
        let Some((prompt, name)) = self.prompt.take().zip(said) else { return };
        match prompt.asks {
            Asks::New(seat, project) => {
                let category = Category { id: String::new(), name };
                // One of that name that is there already takes it.
                view.on(seat, orders, |view, orders| {
                    if !super::drag::is_in(view.store, project, Some(&category)) {
                        orders.push(placed(view.store, project, Some(&category), None));
                    }
                });
            }
            Asks::Other(was, mut own) if was != name => {
                let (was, now) = (key(&was), key(&name));
                let has = |seat: Seat| {
                    let store = view.machines.store(seat);
                    store.is_some_and(|store| store.categories.iter().any(|known| key(&known.name) == now))
                };
                // One machine that has another of that name refuses it: the others would take it, and part from it.
                let refuses = own.iter().position(|(seat, _)| was != now && has(*seat));
                if let Some(refuses) = refuses {
                    own = vec![own.swap_remove(refuses)];
                } else if was != now && !view.machines.stores().any(|(seat, _)| has(seat)) {
                    self.renamed = Some(Renamed { was, now, carried: false });
                }
                orders.extend(own.into_iter().map(|(seat, category_id)| {
                    let named = RenameCategoryParams { category_id, name: name.clone() };
                    Order::tell::<RenameCategory>(named).on(seat)
                }));
            }
            Asks::Other(..) => {}
        }
    }

    /// What is kept of a category follows it to its new name, once a machine has it so: one can refuse it.
    pub(super) fn follows(&mut self, view: &View) {
        let Some(Renamed { was, now, carried }) = &mut self.renamed else { return };
        let (was, now) = (&*was, &*now);
        let has = |one: &str| {
            view.machines.stores().any(|(_, store)| store.categories.iter().any(|known| key(&known.name) == one))
        };
        if !has(now) {
            return;
        }
        let order = &mut self.kept.category_order;
        if !std::mem::replace(carried, true) {
            if self.kept.shut.contains(was) {
                self.kept.shut.insert(now.clone());
            }
            if !order.contains(now)
                && let Some(at) = order.iter().position(|one| one == was)
            {
                order.insert(at, now.clone());
            }
        }
        // A machine that is away has it under the name it had.
        if !has(was) {
            self.kept.shut.remove(was);
            order.retain(|one| one != was);
            self.renamed = None;
        }
    }
}
