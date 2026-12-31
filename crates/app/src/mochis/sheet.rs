//! What covers the conversation of a mochi: its settings, its brain, or the form of a new one.

mod brain;
mod connectors;
mod domains;
pub mod dress;
mod engine;
mod new;
mod remote;
pub mod routines;
pub mod rules;
pub mod runs;
pub mod triggers;

use dress::Dress;
pub use engine::ENGINE;
pub use new::{NEW, WELCOME};
pub use rules::{MORNING, notifies};

use super::{Here, builtin, head, moves};
use crate::{
    app::{Order, View},
    ask::Ask,
    form::{self, Form, Written},
    models::Picker,
    phone,
    sheet::{Look, icon_button},
    texts::{ACTIVE, ARCHIVED, CANCEL, PAUSED, SETTINGS_OF, STATUS, Text},
    theme::{Face, Theme, icon},
};
use api::{
    Empty, MochiId, RoutineId, TriggerId, group,
    mcp::{Connectors, ConnectorsParams},
    mochis::{Get, GetBrain, GetConfig, MochiParams, Standing, Who},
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
/// What is left of its column.
const LEFT: f32 = 48.0;
/// How tall the bar over the page is.
const BAR: f32 = 56.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Settings(MochiId),
    Brain(MochiId),
    /// Only its routines, with the form of one of them or of a new one.
    Routine(MochiId, Option<RoutineId>),
    /// Only what it listens to, in the same way.
    Trigger(MochiId, Option<TriggerId>),
    New,
    /// What holds for them all.
    Engine,
}

pub struct Sheet {
    pub what: What,
    written: Written,
    /// Of its own model, of one more that it may use, and of one for those that work for it.
    pickers: [Picker; 3],
    /// The mochi one of whose routines or triggers is to be written, until its form is there.
    first: Option<MochiId>,
    /// The routine that is being written.
    plan: Option<routines::Plan>,
    wakes: triggers::Wakes,
    dress: Dress,
    uses: connectors::Uses,
    cards: domains::Cards,
    shelf: brain::Shelf,
    /// The person was asked whether what they wrote may be lost.
    leaves: bool,
    /// The mochi that is being made.
    made: new::Made,
}

impl Sheet {
    pub fn of(what: What) -> Self {
        let first = if let What::Routine(id, _) | What::Trigger(id, _) = what { Some(id) } else { None };
        Self {
            what,
            first,
            written: Written::new(),
            pickers: Default::default(),
            plan: None,
            wakes: triggers::Wakes::default(),
            dress: Dress::default(),
            uses: connectors::Uses::default(),
            cards: domains::Cards::default(),
            shelf: brain::Shelf::default(),
            leaves: false,
            made: new::Made::default(),
        }
    }

    /// Whether something in it is lost with it.
    #[cfg(target_os = "android")]
    pub fn holds(&self) -> bool {
        let is_form = matches!(self.what, What::New | What::Routine(..) | What::Trigger(..)) || self.plan.is_some();
        // What is typed in a field is taken as the person leaves it.
        let is_typed = !self.written.is_empty() || self.uses.is_written();
        is_form || is_typed || self.wakes.is_written() || self.cards.is_written()
    }

    /// The mochi it says something of.
    pub const fn about(&self) -> Option<MochiId> {
        match self.what {
            What::Settings(id) | What::Brain(id) | What::Routine(id, _) | What::Trigger(id, _) => Some(id),
            What::New | What::Engine => None,
        }
    }

    pub fn asks(&self) -> Vec<Ask> {
        match self.what {
            What::New | What::Engine | What::Routine(..) => Vec::new(),
            What::Settings(id) | What::Trigger(id, _) => vec![
                Ask::about::<GetConfig>(id, MochiParams { agent_id: id }),
                domains::asks(id),
                Ask::about::<Connectors>(id, ConnectorsParams { agent_id: id.to_string() }),
                Ask::learn::<group::Get>(Empty {}),
            ],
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
        let Self { what, first, written, pickers, plan, wakes, dress, uses, cards, shelf, leaves, made } = self;
        let words = view.set.words;
        // It went to another machine: nothing of it is here to be shown.
        let known = view.store.facts.known::<Get>();
        let is_gone = |id| known.is_some_and(|known| known.profiles.iter().all(|profile| profile.id != id));
        let gone = match *what {
            What::Settings(id) | What::Brain(id) | What::Routine(id, _) | What::Trigger(id, _) => is_gone(id),
            What::New | What::Engine => false,
        };
        orders.extend(gone.then_some(Order::Mochi(None)));
        let name = view.mochi().map(|here| here.profile.own.name.clone()).unwrap_or_default();
        let title = match *what {
            What::New => words.say(NEW).into(),
            What::Engine => words.say(ENGINE).into(),
            What::Brain(_) => words.fill(BRAIN_OF, name),
            What::Routine(..) | What::Trigger(..) => name,
            What::Settings(_) => words.fill(SETTINGS_OF, name),
        };
        let (top, place) =
            place.split_top_bottom_at_y(place.top() + if phone::is_on(ui.ctx()) { phone::HEAD } else { BAR });
        let loses = wakes.is_written().then_some(triggers::DISCARDS);
        let loses = loses.or_else(|| cards.is_written().then_some(domains::DISCARDS));
        *leaves &= loses.is_some();
        if let Some(lets_go) = bar(ui, view, top, &title, loses.filter(|_| *leaves)) {
            let closes = lets_go || loses.is_none();
            orders.extend(closes.then_some(Order::Mochi(None)));
            *leaves = !closes && !*leaves;
        }
        form::page_from(
            ui,
            *view,
            (place, form::WIDE, ("mochi", *what)),
            LEFT,
            (written, orders),
            |form| match *what {
                What::New => made.show(form, &mut pickers[0], dress),
                What::Engine => engine::show(form),
                What::Brain(_) => {
                    let Some(here) = view.mochi() else {
                        return form.wait();
                    };
                    brain::show(form, &here, shelf);
                }
                What::Routine(_, one) => {
                    let Some(here) = view.mochi() else {
                        return form.wait();
                    };
                    if let Some(first) = first.take() {
                        let routine = here.known.routines.iter().find(|routine| Some(routine.id) == one);
                        *plan = Some(routine.map_or_else(|| routines::Plan::new(first), routines::Plan::of));
                    }
                    routines::show(form, &here, one, plan);
                }
                What::Trigger(_, one) => {
                    let Some(here) = view.mochi() else {
                        return form.wait();
                    };
                    if first.take().is_some() {
                        wakes.begin(&here, one);
                    }
                    triggers::show(form, &here, wakes);
                }
                What::Settings(_) => {
                    let Some(here) = view.mochi() else {
                        return form.wait();
                    };
                    identity(form, &here, dress);
                    domains::show(form, &here, cards);
                    if here.profile.builtin.is_none() {
                        rules::rights(form, &here);
                    }
                    rules::writes(form, &here);
                    routines::show(form, &here, None, plan);
                    triggers::show(form, &here, wakes);
                    connectors::show(form, &here, uses);
                    runs::show(form, &here, pickers);
                    remote::show(form, &here);
                }
            },
        );
    }
}

/// What the page is, and the way back to the conversation. When something written would be lost by it, that `asks` first.
/// Says whether the person goes there, and whether they let go of what they wrote.
fn bar(ui: &mut Ui, view: &View, place: Rect, title: &str, asks: Option<Text>) -> Option<bool> {
    let (set, theme) = (view.set, view.set.theme);
    ui.painter().hline(place.x_range(), place.bottom(), Theme::hairline(theme.border));
    let (mut said, mut right) = (None, place.right() - 56.0);
    for (name, look) in
        [(triggers::DISCARD, Look::Outline), (CANCEL, Look::Bare)].into_iter().filter(|_| asks.is_some())
    {
        let name = set.words.say(name);
        let wide = form::button_wide(set, name);
        let room = Rect::from_min_size(pos2(right - wide, place.center().y - 18.0), vec2(wide, 36.0));
        right = room.left() - 8.0;
        if form::button(ui, set, room, ("leaves", name), look) {
            said = Some(look == Look::Outline);
        }
    }
    let title = asks.map_or(title, |asks| set.words.say(asks));
    let title = set.line(title, Theme::text(Face::Title, 16.0, theme.foreground), right - place.left() - 24.0);
    let at = pos2(place.left() + 24.0, place.center().y - title.size().y / 2.0);
    let read = ui.interact(Rect::from_min_size(at, title.size()), ui.scope_id().with("title"), Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, title.text()));
    ui.painter().galley(at, title, theme.foreground);
    let close = pos2(place.right() - 28.0, place.center().y);
    let shuts = icon_button(ui, set, close, icon::CLOSE, 16.0, set.words.say(BACK), true);
    let free = ui.memory(|memory| memory.focused().is_none()) && !egui::Popup::is_any_open(ui.ctx());
    let shuts = shuts || free && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    said.or(shuts.then_some(false))
}

fn identity(form: &mut Form, here: &Here, dress: &mut Dress) {
    let (words, own) = (form.view.set.words, &here.profile.own);
    form.card(words.say(IDENTITY), |form| {
        let shuffled = dress.show(form, here.profile.id, own, words.say(KEPT));
        let lock = builtin::lock(words, here.profile);
        let written = new::fields(form, own, false, lock);
        for (field, value) in shuffled.map(|avatar| ("avatar", avatar)).into_iter().chain(written) {
            form.orders.push(head::put(here, json!({ field: value })));
        }
        let mut all = vec![(Standing::Active, ACTIVE), (Standing::Paused, PAUSED)];
        // One that Boite made stays in the list.
        all.extend(here.profile.builtin.is_none().then_some((Standing::Archived, ARCHIVED)));
        let all: Vec<_> = all.into_iter().map(|(standing, name)| (standing, words.say(name).to_string())).collect();
        if let Some(standing) = form.pick(words.say(STATUS), "", &all, own.status) {
            form.orders.push(match standing {
                Standing::Archived => head::archives(words, here.profile),
                standing => head::put(here, json!({ "status": standing })),
            });
        }
        moves::row(form, here);
        builtin::row(form, here);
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
