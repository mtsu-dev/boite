//! The people, one line each: how their link stands, and what they last wrote or wait for.

use super::{CONTACTS, Hand, UNREAD, WAITING, Wish, asks, is_on, mail};
use crate::{
    app::{Machines, Order, Seat, Shown},
    form::Form,
    sheet::{Look, Setter, icon_button, press},
    texts::Text,
    theme::{Face, RADIUS_MD, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::contacts::{Contact, Link};
use egui::{Align2, Id, Pos2, Rect, Sense, Ui, pos2, vec2};

pub const ADD: Text = Text("Add a contact", "Ajouter un contact");
const SHOW: Text = Text("Show contacts beside the conversations", "Afficher les contacts à côté des conversations");
const HIDE: Text = Text("Hide contacts beside the conversations", "Masquer les contacts à côté des conversations");
const TALL: f32 = 54.0;

/// The word for how a link stands.
pub const fn link(link: Link) -> Text {
    match link {
        Link::Connected => crate::texts::CONNECTED,
        Link::Connecting => Text("Connecting", "Connexion"),
        Link::Offline => Text("Offline", "Hors ligne"),
    }
}

/// The first letters of the first two words of a name, or the first two of its only one.
fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().unwrap_or("?");
    let letters: String = match words.next() {
        Some(second) => first.chars().take(1).chain(second.chars().take(1)).collect(),
        None => first.chars().take(2).collect(),
    };
    letters.to_uppercase()
}

/// Their initials in a round, and a dot for their link.
pub fn face(ui: &Ui, set: &Setter, center: Pos2, contact: &Contact) {
    let theme = set.theme;
    ui.painter().circle_filled(center, 15.0, theme.surface_3);
    let said = Theme::text(Face::Medium, 12.0, theme.muted);
    ui.painter().text(center, Align2::CENTER_CENTER, initials(&contact.name), said.font_id, theme.muted);
    let ink = match contact.link {
        Link::Connected => theme.success,
        Link::Connecting => theme.muted,
        Link::Offline => theme.subtle,
    };
    let dot = center + vec2(11.0, 11.0);
    ui.painter().circle_filled(dot, 6.0, theme.background);
    ui.painter().circle_filled(dot, 4.5, ink);
}

pub fn show(form: &mut Form, hand: &mut Hand) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let head = form.ui.allocate_exact_size(vec2(form.ui.available_width(), 32.0), Sense::hover()).0;
    let title = set.line(words.say(CONTACTS), Theme::text(Face::Title, TEXT_TITLE, theme.foreground), head.width());
    form.read(pos2(head.left(), head.center().y - title.size().y / 2.0), title, theme.foreground);
    if icon_button(form.ui, set, head.right_center() - vec2(12.0, 0.0), icon::PLUS, 16.0, words.say(ADD), true) {
        goes(form, hand, form.view.seat, None);
    }
    let name = if form.view.store.people.beside { HIDE } else { SHOW };
    if icon_button(form.ui, set, head.right_center() - vec2(44.0, 0.0), icon::PANEL_RIGHT, 16.0, words.say(name), true)
    {
        form.orders.push(Order::People(Wish::Beside));
    }
    form.ui.add_space(8.0);
    all(form, hand);
}

/// The lines alone, for a page that has no room for them on its side.
pub fn all(form: &mut Form, hand: &mut Hand) {
    for line in lines(form.view.machines) {
        let who = Some(line.contact.core_id.clone());
        if !shown(form, &line, form.view.shown == Shown::People && hand.who == who) {
            continue;
        }
        goes(form, hand, line.seat, who);
    }
}

/// To one of them, or to where one is added: their page may be another than the one in view.
fn goes(form: &mut Form, hand: &mut Hand, seat: Seat, who: Option<String>) {
    if seat == form.view.seat && form.view.shown == Shown::People {
        hand.meet(who);
    } else {
        form.orders.push(Order::People(Wish::Go(who)).on(seat));
    }
}

/// Somebody that the machines know, and how many things of theirs wait for the person.
pub struct Line<'a> {
    pub seat: Seat,
    pub contact: &'a Contact,
    waiting: usize,
}

/// Those that all the machines know, once each. The machine that has the mochis speaks for the others.
pub fn lines(machines: Machines<'_>) -> Vec<Line<'_>> {
    let (host, mut lines) = (machines.host(), Vec::<Line>::new());
    for (seat, store) in machines.all().into_iter().filter(|(_, store)| is_on(store)) {
        for contact in store.people.state.iter().flat_map(|state| &state.contacts) {
            let core = Some(&*contact.core_id);
            let waiting = asks(store, core).count() + mail(store, core).count();
            match lines.iter_mut().find(|line| line.contact.core_id == contact.core_id) {
                Some(line) => {
                    line.waiting += waiting;
                    if host == Some(seat) {
                        (line.seat, line.contact) = (seat, contact);
                    }
                }
                None => lines.push(Line { seat, contact, waiting }),
            }
        }
    }
    lines
}

fn shown(form: &mut Form, &Line { contact, waiting, .. }: &Line, is_here: bool) -> bool {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let place = form.ui.allocate_exact_size(vec2(form.ui.available_width(), TALL), Sense::hover()).0;
    let place = Rect::from_min_max(place.min - vec2(8.0, 0.0), place.max + vec2(8.0, -2.0));
    if is_here {
        form.ui.painter().rect_filled(place, RADIUS_MD, theme.accent_soft);
    }
    let unread = contact.latest.as_ref().map_or(0, |latest| latest.unread);
    let last = contact.latest.as_ref().map(|latest| latest.text.lines().next().unwrap_or_default());
    let (state, ink) = match (unread, waiting) {
        (0, 0) => (last.filter(|last| !last.is_empty()).unwrap_or(words.say(link(contact.link))).into(), theme.muted),
        (0, waiting) => (words.fill(WAITING, waiting), theme.live),
        (unread, _) => (words.fill(UNREAD, unread), theme.accent_text),
    };
    let name = format!("{}, {}, {state}", contact.name, words.say(link(contact.link)));
    let pressed = press(form.ui, Id::unique(("contact", &contact.core_id)), place, &name, Look::Bare, theme);
    face(form.ui, set, pos2(place.left() + 23.0, place.center().y), contact);
    let (left, wide) = (place.left() + 48.0, place.width() - 58.0);
    let name = set.line(&*contact.name, Theme::text(Face::Medium, TEXT_BODY, theme.foreground), wide);
    let state = set.line(state, Theme::text(Face::Text, TEXT_META, ink), wide);
    let top = place.center().y - (name.size().y + state.size().y) / 2.0;
    let under = top + name.size().y;
    form.ui.painter().galley(pos2(left, top), name, theme.foreground);
    form.ui.painter().galley(pos2(left, under), state, ink);
    pressed.clicked()
}
