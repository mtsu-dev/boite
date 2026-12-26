//! What can be done with a mochi from its face in the list, and which of them ask something or said something new.

use super::{Mochi, What, head, meet};
use crate::{
    app::{Order, Shown, View},
    menu::{self, PIN, UNPIN},
    naming::Named,
    order::State,
    sheet::{Look, press},
    store::News,
    texts::{COPY_PATH, EDIT, OPEN, RENAME, Text},
    theme::{Face, RADIUS_LG, TEXT_META, Theme, icon},
};
use api::mochis::{Get, GetBrain, MochiParams, Open, Who};
use egui::{Id, Pos2, Rect, Response, Ui, pos2, vec2};
use serde_json::json;

const ASKS: [Text; 2] =
    [Text("1 mochi needs you", "1 mochi vous attend"), Text("{} mochis need you", "{} mochis vous attendent")];
const TO_READ: [Text; 2] = [
    Text("1 mochi has replies to read", "1 mochi a des réponses à lire"),
    Text("{} mochis have replies to read", "{} mochis ont des réponses à lire"),
];

/// Opens its menu under the second button, or from the keyboard.
pub fn menu(ui: &Ui, view: &View, mochi: &Mochi, face: &Response, orders: &mut Vec<Order>) {
    menu::beside(ui, face, |ui| {
        let (set, words) = (view.set, view.set.words);
        let known = view.store.facts.known::<Get>();
        let Some(profile) = known.and_then(|known| known.profiles.iter().find(|profile| profile.id == mochi.id)) else {
            return;
        };
        if menu::item(ui, set, icon::ARROW_RIGHT, words.say(OPEN)) {
            orders.push(open(mochi));
        }
        menu::rule(ui, set);
        if menu::item(ui, set, icon::PENCIL, words.say(RENAME)) {
            let named = Named::Mochi(profile.id, profile.revision);
            orders.push(open(mochi));
            orders.push(Order::Name(named, mochi.name.clone()));
        }
        let pinned = profile.own.pinned == Some(true);
        let (mark, does) = if pinned { (icon::PIN_OFF, UNPIN) } else { (icon::PIN, PIN) };
        if menu::item(ui, set, mark, words.say(does)) {
            orders.push(head::change(profile.id, profile.revision, json!({ "pinned": !pinned })));
        }
        if menu::item(ui, set, icon::GEAR, words.say(EDIT)) {
            orders.extend(edit(mochi));
        }
        menu::rule(ui, set);
        head::stand(ui, set, profile, orders);
        menu::rule(ui, set);
        if menu::item(ui, set, icon::COPY, words.say(COPY_PATH)) {
            let who = Who { agent_id: Some(mochi.id), thread_id: None };
            orders.push(Order::ask::<GetBrain>(who, |brain| News::Copy(brain.path)));
        }
    });
}

/// Goes to its conversation.
pub fn open(mochi: &Mochi) -> Order {
    mochi.thread.map_or(meet(mochi.id), |thread| Order::Show(Shown::Thread(thread)))
}

/// Goes to its settings, which cover its conversation.
fn edit(mochi: &Mochi) -> Vec<Order> {
    let what = What::Settings(mochi.id);
    match mochi.thread {
        Some(thread) => vec![Order::Show(Shown::Thread(thread)), Order::Mochi(Some(what))],
        None => vec![Order::ask::<Open>(MochiParams { agent_id: mochi.id }, move |opened| {
            News::Met(opened.thread_id, Some(what))
        })],
    }
}

/// How many ask something, and how many said something that nobody read, up to `right`. A press lists them.
pub fn counts(ui: &Ui, view: &View, mut right: Pos2, orders: &mut Vec<Order>) {
    let (set, theme) = (view.set, view.set.theme);
    let asks = |mochi: &&Mochi| mochi.state == State::Waits;
    let read = |mochi: &&Mochi| mochi.unread > 0 && mochi.state != State::Waits;
    let of = |is: &dyn Fn(&&Mochi) -> bool| view.store.mochis.iter().filter(is).collect::<Vec<_>>();
    for (waits, those, said) in [(false, of(&read), TO_READ), (true, of(&asks), ASKS)] {
        if those.is_empty() {
            continue;
        }
        let said = if those.len() == 1 { set.words.say(said[0]).into() } else { set.words.fill(said[1], those.len()) };
        let ink = if waits { theme.live } else { theme.foreground };
        let count = set.line(those.len().to_string(), Theme::text(Face::Title, TEXT_META, ink), 60.0);
        let place = Rect::from_min_max(right - vec2(count.size().x + 27.0, 12.0), right + vec2(0.0, 12.0));
        let pressed = press(ui, Id::unique(("mochis", waits)), place, &said, Look::Bare, theme).on_hover_text(&said);
        if waits {
            ui.painter().rect_filled(place, RADIUS_LG, theme.live_soft);
            ui.painter().circle_filled(pos2(place.left() + 11.0, right.y), 4.0, ink);
        } else {
            ui.painter().circle_stroke(pos2(place.left() + 11.0, right.y), 3.5, egui::Stroke::new(1.5, ink));
        }
        ui.painter().galley(pos2(place.left() + 20.0, right.y - count.size().y / 2.0), count, ink);
        menu::under(&pressed, |ui| {
            for mochi in &those {
                let said = super::said(view, mochi);
                if menu::told(ui, set, icon::BOT, &mochi.name, &said[1..].join(", ")) {
                    orders.push(open(mochi));
                }
            }
        });
        right.x = place.left() - 4.0;
    }
}
