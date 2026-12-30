//! The projects that belong together with one here, under it in the list: the conversations that a contact opens, by
//! who they are of and on which machine. They are read and written to in a dialog, for they are of somebody else.

use super::{
    is_on,
    over::{self, Over},
    shares::{self, Open},
};
use crate::{
    app::{Order, View},
    logo,
    sheet::{Look, icon_button, press},
    texts::{Text, YOU},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::{
    ProjectId,
    shared::{self, Connection, Scope, SharedThread, State},
};
use egui::{Id, Rect, Ui, pos2};

pub const HEADING: Text = Text("Shared project", "Projet partagé");
const NO_THREADS: Text = Text("No allowed conversations.", "Aucune conversation autorisée.");
pub const OFFLINE: Text = Text("Contact offline", "Contact hors ligne");

/// A line of the card of a project, about what is shared in it.
pub enum Listed<'a> {
    /// This machine, over its own conversations.
    Here(&'a str),
    Them(&'a shared::View, &'a Open),
    Thread(&'a Open, &'a SharedThread),
    /// What is said of the conversations of one that is shared, by its name.
    Says(&'a str, Text),
    /// The same, and of all of them with no name.
    Refused(&'a str, &'a str),
}

impl Listed<'_> {
    /// What it is known by among those of its project.
    pub fn id(&self) -> Id {
        match self {
            Self::Here(_) => Id::unique("shared here"),
            Self::Them(one, _) => Id::unique(("shared by", &one.shared.id)),
            Self::Thread(open, thread) => {
                Id::unique(("shared conversation", &open.scope.shared_project_id, thread.place.thread_id.as_str()))
            }
            Self::Says(of, _) | Self::Refused(of, _) => Id::unique(("shared says", of)),
        }
    }
}

/// Whether there can be something shared: a contact whose Boite knows how, while they are on.
fn can(view: &View) -> bool {
    let state = view.store.people.state.as_ref().filter(|_| is_on(view.store));
    state.is_some_and(|state| state.contacts.iter().any(knows))
}

/// Whether the Boite of a contact knows of projects that belong together.
pub fn knows(contact: &api::contacts::Contact) -> bool {
    contact.capabilities.as_ref().is_some_and(|all| all.get("sharedProjects") == Some(&1))
}

/// Has what is shared in a project be known as long as its card is open.
pub fn tend(view: &View, project: Option<ProjectId>, is_open: bool, orders: &mut Vec<Order>) {
    let Some(project) = project else { return };
    let is_wanted = is_open && can(view);
    if is_wanted != view.store.people.shares.list.contains(&project) {
        orders.push(Order::People(super::Wish::Lists(project, is_wanted)));
    }
}

/// The active ones of a project, with what is known of each.
fn all<'a>(view: &View<'a>, project: ProjectId) -> impl Iterator<Item = (&'a shared::View, &'a Open)> {
    let shares = &view.store.people.shares;
    let all = shares.of(project).into_iter().flat_map(|known| &known.all);
    let all = all.filter(|one| one.shared.state == State::Active);
    all.filter_map(|one| Some((one, shares.open(&one.shared.id)?)))
}

/// What stands over the conversations of this machine.
pub fn above<'a>(view: &View<'a>, project: ProjectId) -> Option<Listed<'a>> {
    let machine = all(view, project).map(|(one, open)| open.machine(&one.local)).next()?;
    Some(Listed::Here(machine.unwrap_or(&view.store.machine)))
}

/// What stands under them.
pub fn under<'a>(view: &View<'a>, project: ProjectId) -> Vec<Listed<'a>> {
    let mut lines = Vec::new();
    for (one, open) in all(view, project) {
        lines.push(Listed::Them(one, open));
        let before = lines.len();
        lines.extend(open.theirs().map(|thread| Listed::Thread(open, thread)));
        let of = &*one.shared.id;
        let is_there = one.connection == Connection::Connected;
        match &open.refused {
            Some(why) => lines.push(Listed::Refused(of, why)),
            None if !is_there || open.is_partial => lines.push(Listed::Says(of, OFFLINE)),
            None if open.threads.is_some() && lines.len() == before => lines.push(Listed::Says(of, NO_THREADS)),
            None => {}
        }
    }
    let refused = view.store.people.shares.of(project).and_then(|known| known.refused.as_deref());
    lines.extend(refused.map(|why| Listed::Refused("", why)));
    lines
}

pub fn line(ui: &mut Ui, view: &View, line: &Listed, place: Rect) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let middle = place.center().y;
    let says = |text: &str, ink, left: f32, wide: f32| {
        let said = set.line(text, Theme::text(Face::Text, TEXT_META, ink), wide);
        let spot = Rect::from_min_size(pos2(place.left() + left, middle - said.size().y / 2.0), said.size());
        ui.painter().galley(spot.min, said, ink);
        let id = ui.scope_id().with(("shared", text, spot.top().to_bits()));
        let told = ui.interact(spot, id, egui::Sense::hover());
        told.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
        told
    };
    match line {
        Listed::Here(machine) => {
            says(&format!("{} · {machine}", words.say(YOU)), theme.suggestion, 10.0, place.width() - 20.0);
        }
        Listed::Them(one, open) => {
            let who = match open.machine(&one.remote) {
                Some(machine) => format!("{} · {machine}", one.contact.name),
                None => one.contact.name.clone(),
            };
            says(&who, theme.suggestion, 10.0, place.width() - 48.0);
            let name = format!("{}: {}", words.say(HEADING), one.contact.name);
            ui.push_id(&one.shared.id, |ui| {
                if icon_button(ui, set, pos2(place.right() - 17.0, middle), icon::SLIDERS, 13.0, &name, true) {
                    over::open(ui.ctx(), Over::Project(open.scope.clone()));
                }
            });
        }
        Listed::Thread(open, thread) => {
            let id = line.id();
            let title = &thread.agent.title;
            let contact = open.view.as_ref().map_or("", |one| &one.contact.name);
            let name = format!("{title}, {}", words.fill(over::WITH, contact));
            let pressed = press(ui, id, place, &name, Look::Bare, theme);
            let ink = if pressed.hovered() || pressed.has_focus() { theme.foreground } else { theme.muted };
            let agent = thread.agent.agent.split(' ').next().unwrap_or_default();
            logo::show(ui, set, agent, title, pos2(place.left() + 17.0, middle), 13.0);
            let said = set.line(title, Theme::text(Face::Text, TEXT_META, ink), place.width() - 42.0);
            ui.painter().galley(pos2(place.left() + 31.0, middle - said.size().y / 2.0), said, ink);
            if pressed.on_hover_text(title).clicked() {
                over::open(ui.ctx(), Over::Thread(open.scope.clone(), Box::new((*thread).clone())));
            }
        }
        Listed::Says(_, text) => drop(says(words.say(*text), theme.subtle, 10.0, place.width() - 20.0)),
        Listed::Refused(_, why) => {
            says(why, theme.danger, 10.0, place.width() - 20.0).on_hover_text(*why);
        }
    }
}

/// The names of the contacts that a project here is shared with, and how that stands.
pub fn with<'a>(view: &View<'a>, project: ProjectId, core: &'a str) -> impl Iterator<Item = &'a shared::View> {
    let known = view.store.people.shares.of(project);
    known.into_iter().flat_map(|known| &known.all).filter(move |one| one.contact.core_id == core)
}

/// The conversation that a project is asked for in the name of.
pub fn scope(view: &View, project: ProjectId, id: &str) -> Option<Scope> {
    let thread_id = view.store.people.shares.of(project)?.by?;
    Some(Scope { thread_id, shared_project_id: id.into() })
}

/// What a project that a contact shares is called by them.
pub fn name<'a>(contact: &'a api::contacts::Contact, of: &shared::Place) -> Option<&'a str> {
    contact.offers.iter().find(|offer| shares::place(offer, &contact.core_id) == *of).map(|offer| &*offer.name)
}

/// How tall a line of these is.
pub const TALL: f32 = 28.0;
