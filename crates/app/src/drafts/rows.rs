//! The conversations that are written and not sent, each a row of the list: one that waits for its machine says so, and
//! one that could not begin says why.

use super::{Drafts, Unsent, Written, failure};
use crate::{
    app::{Order, Seat, Shown, View},
    cut, menu, phone,
    sheet::{Look, press},
    texts::{NEW_CONVERSATION, OPEN, Text},
    theme::{Face, RADIUS_MD, Theme, icon},
};
use api::{ProjectId, projects::ProjectKind};
use egui::{Id, Rect, Sense, Ui, pos2, vec2};

pub const STARTS_LATER: Text = Text("Starts when {} is back", "Démarre au retour de {}");
const STARTING: Text = Text("Starting on {}", "Démarrage sur {}");
const NOT_STARTED: Text = Text("Not started: {}", "Non démarré : {}");
const CANCEL_START: Text = Text("Cancel the start", "Annuler le démarrage");
const DELETE_DRAFT: Text = Text("Delete draft", "Supprimer le brouillon");
/// How much of a long one its tooltip says.
const SAID: usize = 120;
const LINE: f32 = 38.0;

/// How high one is.
pub fn tall(view: &View) -> f32 {
    LINE + phone::grown(view.set.ctx).0
}

#[derive(Clone, Debug, PartialEq)]
enum Stands {
    Written,
    Sent,
    Failed(String),
}

/// One of them, as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub shown: Shown,
    /// The first line of what is written.
    text: String,
    stands: Stands,
    since: i64,
}

impl Entry {
    fn of(shown: Shown, written: &Written) -> Self {
        let sent = written.queued.first().or(written.leaving.first());
        let stands = match sent {
            Some(item) => failure(item).map_or(Stands::Sent, |why| Stands::Failed(why.into())),
            None => Stands::Written,
        };
        let text = if written.text.trim().is_empty() { sent.map_or("", |item| &item.text) } else { &written.text };
        let text = text.trim().lines().next().unwrap_or_default().into();
        Self { shown, text, stands, since: written.since }
    }
}

impl Drafts {
    /// The newest first. Those that leave no trace are in no list.
    pub fn entries(&self) -> Vec<Entry> {
        let private = |shown: &Shown| matches!(shown, Shown::Unsent(Unsent { incognito: true, .. }));
        let all = self.boxes.iter().filter(|(shown, _)| shown.draft().is_some() && !private(shown));
        let written = all.filter(|(_, written)| !written.is_vacant());
        let mut entries: Vec<_> = written.map(|(shown, written)| Entry::of(*shown, written)).collect();
        entries.sort_by(|one, other| (other.since, &one.text).cmp(&(one.since, &other.text)));
        entries
    }
}

/// Those of a project, for the head of its card. The drafts have those of no project too.
pub fn of<'a>(view: &View<'a>, project: ProjectId) -> impl Iterator<Item = &'a Entry> + use<'a> {
    let apart = view.store.apart() == Some(project);
    view.store.drafts.iter().filter(move |entry| match entry.shown.draft().flatten() {
        Some(own) => own == project,
        None => apart,
    })
}

/// Those of no project, over the list, as long as there is no card for them.
pub fn loose(ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
    let apart = view.store.projects.iter().any(|project| project.kind == Some(ProjectKind::Drafts));
    let none = |entry: &&Entry| !apart && entry.shown.draft() == Some(None);
    for entry in view.store.drafts.iter().filter(none) {
        let place = ui.allocate_response(vec2(ui.available_width(), tall(view) + 4.0), Sense::hover()).rect;
        let place = place.with_max_y(place.top() + tall(view));
        ui.painter().rect_filled(place, RADIUS_MD, view.set.theme.card);
        row(ui, view, entry, place, orders);
    }
}

/// One of them. A press opens it, and its menu cancels what waits or deletes it.
pub fn row(ui: &mut Ui, view: &View, entry: &Entry, place: Rect, orders: &mut Vec<Order>) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let on = view.shown == entry.shown;
    let ground = if on { theme.card.blend(theme.active) } else { theme.card };
    ui.painter().rect_filled(place, RADIUS_MD, ground);
    let name = if entry.text.is_empty() { words.say(NEW_CONVERSATION) } else { &entry.text };
    let pressed = press(ui, Id::unique(("draft", view.seat, entry.shown)), place, name, Look::Bare, theme);
    let machine = &view.store.machine;
    let (mark, ink, about) = match &entry.stands {
        Stands::Written => (icon::PENCIL, theme.accent_text, None),
        Stands::Sent if view.store.connected => (icon::CLOCK, theme.accent_text, Some(words.fill(STARTING, machine))),
        Stands::Sent => (icon::CLOCK, theme.muted, Some(words.fill(STARTS_LATER, machine))),
        Stands::Failed(why) => (icon::ALERT, theme.danger, Some(words.fill(NOT_STARTED, why))),
    };
    let mark = set.icon(mark, 14.0, ink);
    ui.painter().galley(pos2(place.left() + 14.0, place.center().y) - mark.size() / 2.0, mark, ink);
    let title = set.line(name, Theme::text(Face::Text, phone::grown(set.ctx).1, theme.foreground), f32::INFINITY);
    let half = title.size().y / 2.0;
    let line = Rect::from_x_y_ranges(
        place.left() + 31.0..=place.right() - 11.0,
        place.center().y - half..=place.center().y + half,
    );
    cut::title(ui, title, line);
    let lead: String = name.chars().take(SAID).collect();
    let said = about.map_or(lead.clone(), |about| format!("{lead}\n{about}"));
    ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_description(&*said));
    menu::beside(ui, &pressed, |ui| {
        if menu::item(ui, set, icon::ARROW_RIGHT, words.say(OPEN)) {
            orders.push(Order::Draft(Wish::Open(entry.shown)));
        }
        let waits = entry.stands != Stands::Written;
        if waits && menu::item(ui, set, icon::CLOSE, words.say(CANCEL_START)) {
            orders.push(Order::Draft(Wish::Cancel(entry.shown)));
        }
        menu::rule(ui, set);
        if menu::item(ui, set, icon::TRASH, words.say(DELETE_DRAFT)) {
            orders.push(Order::Draft(Wish::Delete(entry.shown)));
        }
    });
    if pressed.on_hover_text(said).clicked() {
        orders.push(Order::Draft(Wish::Open(entry.shown)));
    }
}

/// What a person wants of a conversation that is not sent.
#[derive(Clone, Copy, Debug)]
pub enum Wish {
    Open(Shown),
    /// Takes back what was sent and did not begin.
    Cancel(Shown),
    Delete(Shown),
    /// Has the one in view begin in this project, or in none.
    Settle(Option<ProjectId>),
    /// The same on another machine.
    Hand(Seat, Option<ProjectId>),
    /// Has the one in view leave no trace, or leave one again.
    Incognito,
}
