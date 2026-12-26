//! What covers the conversation of a mochi: its settings, its brain, or the form of a new one.

mod brain;
mod engine;
mod new;
mod remote;
pub mod routines;
mod rules;
pub mod runs;

pub use engine::ENGINE;
pub use new::NEW;
pub use rules::{MORNING, notifies};

use super::{Here, head};
use crate::{
    app::{Order, View},
    ask::Ask,
    form::{self, Form, Written},
    models::Picker,
    sheet::icon_button,
    texts::{PAUSED, SETTINGS_OF, STATUS, Text},
    theme::{Face, Theme, icon},
};
use api::{
    MochiId, RoutineId,
    mochis::{GetBrain, GetConfig, MochiParams, Standing, Who},
    notebooks::{List, ListItems, ListItemsParams, ListTidies},
};
use egui::{Key, Modifiers, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use serde_json::json;

const BRAIN_OF: Text = Text("{}'s brain", "Cerveau de {}");
const BACK: Text = Text("Back to the conversation", "Retour à la discussion");
const IDENTITY: Text = Text("Identity", "Identité");
const KEPT: Text = Text(
    "The identity and memory stay when you change its model.",
    "Changer de modèle conserve son identité et sa mémoire.",
);
/// How tall the bar over the page is.
const BAR: f32 = 56.0;
const ACTIVE: Text = Text("Active", "Actif");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Settings(MochiId),
    Brain(MochiId),
    /// Only its routines, with the form of one of them or of a new one.
    Routine(MochiId, Option<RoutineId>),
    New,
    /// What holds for them all.
    Engine,
}

pub struct Sheet {
    pub what: What,
    written: Written,
    /// Of its own model, and of one more that it may use.
    pickers: [Picker; 2],
    /// The mochi one of whose routines is to be written, until its form is there.
    first: Option<MochiId>,
    /// The routine that is being written.
    plan: Option<routines::Plan>,
    /// The mochi that is being made.
    made: new::Made,
}

impl Sheet {
    pub fn of(what: What) -> Self {
        let first = if let What::Routine(id, _) = what { Some(id) } else { None };
        Self {
            what,
            first,
            written: Written::new(),
            pickers: Default::default(),
            plan: None,
            made: new::Made::default(),
        }
    }

    /// The mochi it says something of.
    pub const fn about(&self) -> Option<MochiId> {
        match self.what {
            What::Settings(id) | What::Brain(id) | What::Routine(id, _) => Some(id),
            What::New | What::Engine => None,
        }
    }

    pub fn asks(&self) -> Vec<Ask> {
        match self.what {
            What::New | What::Engine | What::Routine(..) => Vec::new(),
            What::Settings(id) => vec![Ask::about::<GetConfig>(id, MochiParams { agent_id: id })],
            What::Brain(id) => {
                let who = Who { agent_id: Some(id), thread_id: None };
                vec![
                    Ask::about::<GetBrain>(id, who),
                    Ask::about::<List>(id, who),
                    Ask::about::<ListItems>(id, ListItemsParams { who, waiting: None }),
                    Ask::about::<ListTidies>(id, who),
                ]
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let Self { what, first, written, pickers, plan, made } = self;
        let words = view.set.words;
        let name = view.mochi().map(|here| here.profile.own.name.clone()).unwrap_or_default();
        let title = match *what {
            What::New => words.say(NEW).into(),
            What::Engine => words.say(ENGINE).into(),
            What::Brain(_) => words.fill(BRAIN_OF, name),
            What::Routine(..) => name,
            What::Settings(_) => words.fill(SETTINGS_OF, name),
        };
        let (top, place) = place.split_top_bottom_at_y(place.top() + BAR);
        bar(ui, view, top, &title, orders);
        form::page(ui, *view, (place, form::WIDE, ("mochi", *what)), (written, orders), |form| match *what {
            What::New => made.show(form, &mut pickers[0]),
            What::Engine => engine::show(form),
            What::Brain(_) => {
                let Some(here) = view.mochi() else {
                    return form.wait();
                };
                brain::show(form, &here);
            }
            What::Routine(_, one) => {
                let Some(here) = view.mochi() else {
                    return form.wait();
                };
                if let Some(first) = first.take() {
                    let routine = here.known.routines.iter().find(|routine| Some(routine.id) == one);
                    *plan = Some(routine.map_or_else(|| routines::Plan::new(first), routines::Plan::of));
                }
                routines::show(form, &here, plan);
            }
            What::Settings(_) => {
                let Some(here) = view.mochi() else {
                    return form.wait();
                };
                identity(form, &here);
                rules::rights(form, &here);
                rules::writes(form, &here);
                routines::show(form, &here, plan);
                runs::show(form, &here, pickers);
                remote::show(form, &here);
            }
        });
    }
}

/// What the page is, and the way back to the conversation.
fn bar(ui: &mut Ui, view: &View, place: Rect, title: &str, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    ui.painter().hline(place.x_range(), place.bottom(), Theme::hairline(theme.border));
    let said = set.line(title, Theme::text(Face::Title, 16.0, theme.foreground), place.width() - 80.0);
    let at = pos2(place.left() + 24.0, place.center().y - said.size().y / 2.0);
    let read = ui.interact(Rect::from_min_size(at, said.size()), ui.scope_id().with("title"), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
    ui.painter().galley(at, said, theme.foreground);
    let close = pos2(place.right() - 28.0, place.center().y);
    let shuts = icon_button(ui, set, close, icon::CLOSE, 16.0, set.words.say(BACK), true);
    let free = ui.memory(|memory| memory.focused().is_none()) && !egui::Popup::is_any_open(ui.ctx());
    if shuts || free && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
        orders.push(Order::Mochi(None));
    }
}

fn identity(form: &mut Form, here: &Here) {
    let (words, own) = (form.view.set.words, &here.profile.own);
    form.card(words.say(IDENTITY), |form| {
        let shuffled = new::face(form, here.profile.id, own, words.say(KEPT));
        for (field, value) in shuffled.map(|avatar| ("avatar", avatar)).into_iter().chain(new::fields(form, own, false))
        {
            form.orders.push(head::put(here, json!({ field: value })));
        }
        let all = [(Standing::Active, words.say(ACTIVE)), (Standing::Paused, words.say(PAUSED))];
        let all = all.map(|(standing, name)| (standing, name.to_string()));
        if let Some(standing) = form.pick(words.say(STATUS), "", &all, own.status) {
            form.orders.push(head::put(here, json!({ "status": standing })));
        }
    });
}

/// The room of several things at the end of a line, from the right.
fn beside(rect: Rect, wide: &[f32]) -> Vec<Rect> {
    let mut right = rect.right();
    let mut places: Vec<_> = wide
        .iter()
        .rev()
        .map(|wide| {
            let place = Rect::from_min_size(pos2(right - wide, rect.center().y - 18.0), vec2(*wide, 36.0));
            right -= wide + 8.0;
            place
        })
        .collect();
    places.reverse();
    places
}
