//! One contact: what the two write to each other, and beside it what waits, what is shared and what is known of them.

use super::{
    CONTACTS, Hand, asks, chat, mail,
    rows::{face, link},
    side::{self, Side},
};
use crate::{
    app::{Order, View},
    form::{Written, button, button_wide, page},
    sheet::{Look, Setter, icon_button, press},
    texts::{DETAILS, PROJECTS, RECONNECT, SEE, Text},
    theme::{COLUMN, Face, RADIUS_MD, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::contacts::{Contact, Link, Role, Update, UpdateParams};
use egui::{Color32, Id, Rect, ScrollArea, Ui, UiBuilder, pos2, vec2};

const LAST_SEEN: Text = Text("Seen {}", "Vu {}");
const RENAME: Text = Text("Rename {}", "Renommer {}");
const DIRECT: Text = Text("Direct messages", "Messages directs");
const WAIT_FOR_YOU: Text = Text("{} waiting for your answer", "{} en attente de votre réponse");
const THEY_WAIT: Text = Text(
    "Waiting for the other person to reconnect. Keep Boite open.",
    "En attente de la reconnexion de votre contact. Gardez Boite ouverte.",
);
const SEE_LAN: Text =
    Text("Check that you are both on the same local network.", "Vérifiez que vous êtes sur le même réseau local.");
const SEE_FUNNEL: Text = Text(
    "Check your internet connection and ask the other person to check Funnel.",
    "Vérifiez votre connexion internet et demandez à votre contact de vérifier Funnel.",
);
const SEE_TAILSCALE: Text = Text(
    "Check that Tailscale is connected and the other machine is still shared with you.",
    "Vérifiez que Tailscale est connecté et que votre contact partage toujours sa machine avec vous.",
);
const HEAD: f32 = 65.0;
const SIDE: f32 = 380.0;
/// The page is as wide as this to have both the messages and what is beside them.
const BOTH: f32 = 800.0;

pub fn show(
    ui: &mut Ui,
    view: &View,
    (place, two): (Rect, bool),
    (written, orders): (&mut Written, &mut Vec<Order>),
    (hand, contact): (&mut Hand, &Contact),
) {
    let core = Some(&*contact.core_id);
    let waiting = asks(view.store, core).count() + mail(view.store, core).count();
    if !std::mem::replace(&mut hand.met, true) && waiting > 0 {
        hand.side = Some(Side::Requests);
    }
    let (top, rest) = place.split_top_bottom_at_y(place.top() + HEAD);
    ui.painter().hline(top.x_range(), top.bottom(), Theme::hairline(view.set.theme.border));
    head(ui, view, (top, two), (hand, contact), waiting);
    if !chat::is_there(view, contact) {
        // Nothing can be written to them: the rest is the page.
        super::left_talk(view, orders);
        let shown = hand.side.unwrap_or(if waiting > 0 { Side::Requests } else { Side::Projects });
        page(ui, *view, (rest, crate::form::WIDE, ("contact", &contact.core_id)), (written, orders), |form| {
            super::hub::stale(form);
            side::show(form, hand, (contact, shown));
        });
        return;
    }
    let mut talk = rest;
    if let Some(shown) = hand.side {
        let docked = rest.width() >= BOTH;
        let aside = if docked { rest.with_min_x(rest.right() - SIDE) } else { rest };
        if docked {
            talk.max.x = aside.left();
            ui.painter().vline(aside.left(), aside.y_range(), Theme::hairline(view.set.theme.border));
        }
        page(ui, *view, (aside, f32::INFINITY, ("beside", &contact.core_id)), (written, orders), |form| {
            side::show(form, hand, (contact, shown));
        });
        if !docked {
            return;
        }
    }
    let wide = (talk.width() - 40.0).min(COLUMN);
    let mut column = Rect::from_center_size(talk.center(), vec2(wide, talk.height() - 24.0));
    repair(ui, view.set, &mut column, contact, orders);
    if waiting > 0 && hand.side != Some(Side::Requests) {
        let said = view.set.words.fill(WAIT_FOR_YOU, waiting);
        if line(ui, view.set, &mut column, (icon::INBOX, view.set.theme.live), (&said, Some(SEE))) {
            hand.side = Some(Side::Requests);
        }
    }
    topics(ui, view, &mut column, (hand, contact));
    chat::show(ui, view, column, hand, contact, orders);
}

/// Who it is, how the link stands, and the doors to the rest.
fn head(ui: &Ui, view: &View, (place, two): (Rect, bool), (hand, contact): (&mut Hand, &Contact), waiting: usize) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let mut left = place.left() + 20.0;
    let middle = place.center().y;
    if !two {
        if icon_button(ui, set, pos2(left + 8.0, middle), icon::ARROW_LEFT, 16.0, words.say(CONTACTS), true) {
            hand.meet(None);
        }
        left += 32.0;
    }
    face(ui, set, pos2(left + 15.0, middle), contact);
    left += 44.0;
    let mut right = place.right() - 16.0;
    let mut door = |side: Side, sign: char, name: &str, count: usize| {
        let on = hand.side == Some(side);
        let tag =
            (count > 0).then(|| set.line(count.to_string(), Theme::text(Face::Medium, TEXT_META, theme.live), 60.0));
        let wide = 34.0 + tag.as_ref().map_or(0.0, |tag| tag.size().x + 6.0);
        let spot = Rect::from_min_size(pos2(right - wide, middle - 16.0), vec2(wide, 32.0));
        right = spot.left() - 4.0;
        if on {
            ui.painter().rect_filled(spot, RADIUS_MD, theme.active);
        }
        let full = if count > 0 { format!("{name}, {count}") } else { name.into() };
        let pressed = press(ui, Id::unique(("beside a contact", name)), spot, &full, Look::Bare, theme);
        if pressed.on_hover_text(&full).clicked() {
            hand.side = (!on).then_some(side);
        }
        let ink = if on { theme.foreground } else { theme.muted };
        let sign = set.icon(sign, 17.0, ink);
        ui.painter().galley(pos2(spot.left() + 8.0, middle - sign.size().y / 2.0), sign, ink);
        if let Some(tag) = tag {
            ui.painter().galley(pos2(spot.left() + 32.0, middle - tag.size().y / 2.0), tag, theme.live);
        }
    };
    door(Side::Details, icon::INFO, words.say(DETAILS), 0);
    door(Side::Projects, icon::FOLDER, words.say(PROJECTS), 0);
    if waiting > 0 {
        door(Side::Requests, icon::INBOX, words.say(super::hub::REQUESTS), waiting);
    }
    let wide = right - left - 12.0;
    let name = set.line(&*contact.name, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), wide);
    let ink = if contact.link == Link::Connected { theme.success } else { theme.muted };
    let stands = set.line(words.say(link(contact.link)), Theme::text(Face::Medium, TEXT_META, ink), wide);
    let machine = set.line(&*contact.machine, Theme::text(Face::Text, TEXT_META, theme.muted), wide - stands.size().x);
    let above = middle - (name.size().y + stands.size().y) / 2.0;
    let under = above + name.size().y;
    let spot = Rect::from_min_size(pos2(left - 6.0, above - 1.0), name.size() + vec2(12.0, 2.0));
    let named = words.fill(RENAME, &contact.name);
    if press(ui, Id::unique("rename a contact"), spot, &named, Look::Bare, theme).on_hover_text(&named).clicked() {
        (hand.side, hand.renames) = (Some(Side::Details), true);
    }
    ui.painter().galley(pos2(left, above), name, theme.foreground);
    let spot = Rect::from_min_size(pos2(left, under), stands.size());
    if let Some(at) = contact.last_seen_at {
        let seen = ui.interact(spot, Id::unique("link of a contact"), egui::Sense::hover());
        seen.on_hover_text(words.fill(LAST_SEEN, words.ago(at)));
    }
    ui.painter().galley(spot.min, stands, ink);
    ui.painter().galley(pos2(spot.right() + 8.0, under), machine, theme.muted);
}

/// One line between the person and the messages, with what it leads to at its end.
fn line(
    ui: &Ui,
    set: &Setter,
    place: &mut Rect,
    (sign, ink): (char, Color32),
    (text, does): (&str, Option<Text>),
) -> bool {
    let theme = set.theme;
    let does = does.map(|does| set.words.say(does));
    let wide = does.map_or(0.0, |does| button_wide(set, does) + 8.0);
    let said = set.text(text, Theme::text(Face::Text, TEXT_META, theme.foreground), place.width() - wide - 52.0);
    let tall = (said.size().y + 16.0).max(44.0);
    let ground = Rect::from_min_size(place.min, vec2(place.width(), tall));
    place.min.y = ground.bottom() + 8.0;
    ui.painter().rect_filled(ground, RADIUS_MD, theme.surface_2);
    let sign = set.icon(sign, 16.0, ink);
    ui.painter().galley(pos2(ground.left() + 12.0, ground.center().y - sign.size().y / 2.0), sign, ink);
    ui.painter().galley(pos2(ground.left() + 38.0, ground.center().y - said.size().y / 2.0), said, theme.foreground);
    does.is_some_and(|does| {
        let spot = Rect::from_min_size(pos2(ground.right() - wide, ground.center().y - 16.0), vec2(wide - 6.0, 32.0));
        button(ui, set, spot, (text, does), Look::Outline)
    })
}

/// Why the two are not linked, and a way to try again for who called the other.
fn repair(ui: &Ui, set: &Setter, place: &mut Rect, contact: &Contact, orders: &mut Vec<Order>) {
    if contact.link == Link::Connected {
        return;
    }
    let url = contact.url.as_ref().filter(|_| contact.role == Role::Guest);
    let why = match url {
        None => THEY_WAIT,
        Some(_) if contact.lan => SEE_LAN,
        Some(url) if url.starts_with("https:") => SEE_FUNNEL,
        Some(_) => SEE_TAILSCALE,
    };
    let said = set.words.say(why);
    if line(ui, set, place, (icon::PLUG, set.theme.muted), (said, url.map(|_| RECONNECT))) {
        let params = UpdateParams { core_id: contact.core_id.clone(), name: None, trusted: None, url: url.cloned() };
        orders.push(Order::tell::<Update>(params));
    }
}

/// What the two write to each other, then one for each of the conversations of agents that are in touch.
fn topics(ui: &mut Ui, view: &View, place: &mut Rect, (hand, contact): (&mut Hand, &Contact)) {
    let (set, theme, words) = (view.set, view.set.theme, view.set.words);
    let relations = view.store.people.state.iter().flat_map(|state| &state.relations);
    let relations: Vec<_> = relations.filter(|relation| relation.core_id == contact.core_id).collect();
    if hand.topic.as_ref().is_some_and(|topic| relations.iter().all(|relation| relation.id != *topic)) {
        hand.topic = None;
    }
    if relations.is_empty() {
        return;
    }
    let (strip, rest) = place.split_top_bottom_at_y(place.top() + 34.0);
    *place = rest.with_min_y(rest.top() + 6.0);
    let unread = contact.latest.as_ref().map_or(0, |latest| latest.unread);
    let direct = if unread > 0 { format!("{} {unread}", words.say(DIRECT)) } else { words.say(DIRECT).into() };
    let all =
        std::iter::once((None, direct)).chain(relations.iter().map(|one| (Some(&one.id), one.local.title.clone())));
    ui.scope_builder(UiBuilder::new().max_rect(strip).id_salt("topics"), |ui| {
        ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (topic, name) in all {
                    let on = hand.topic.as_ref() == topic;
                    let ink = if on { theme.foreground } else { theme.muted };
                    let said = set.line(
                        &*name,
                        Theme::text(if on { Face::Medium } else { Face::Text }, TEXT_META, ink),
                        240.0,
                    );
                    let spot = ui.allocate_exact_size(vec2(said.size().x + 20.0, 30.0), egui::Sense::hover()).0;
                    if on {
                        ui.painter().rect_filled(spot, RADIUS_MD, theme.active);
                    }
                    if press(ui, Id::unique(("topic", topic)), spot, &name, Look::Bare, theme).clicked() {
                        hand.topic = topic.cloned();
                    }
                    ui.painter().galley(spot.center() - said.size() / 2.0, said, ink);
                }
            });
        });
    });
}
