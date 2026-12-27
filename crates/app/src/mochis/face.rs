//! What can be done with a mochi from its face in the list, and which of them ask something or said something new.

use super::{Mochi, What, afresh, card, head, meet, merge, moves};
use crate::{
    app::{Order, Seat, Shown, View},
    menu::{self, PIN, UNPIN},
    naming::Named,
    order::State,
    sheet::{Look, meta, press},
    store::News,
    texts::{COPY_PATH, EDIT, OPEN, RENAME, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::mochis::{Get, GetBrain, MochiParams, Open, Standing, Who};
use egui::{Color32, Galley, Id, Pos2, Rect, Response, Sense, Ui, pos2, vec2};
use serde_json::json;
use std::sync::Arc;

const ASKS: [Text; 2] =
    [Text("1 mochi needs you", "1 mochi vous attend"), Text("{} mochis need you", "{} mochis vous attendent")];
const TO_READ: [Text; 2] = [
    Text("1 mochi has replies to read", "1 mochi a des réponses à lire"),
    Text("{} mochis have replies to read", "{} mochis ont des réponses à lire"),
];

/// How wide what the pointer shows is.
const GLANCE: f32 = 290.0;

/// Opens its menu under the second button, or from the keyboard.
pub fn menu(ui: &Ui, view: &View, mochi: &Mochi, face: &Response, orders: &mut Vec<Order>) {
    menu::beside(ui, face, |ui| {
        let (set, words) = (view.set, view.set.words);
        let known = view.store.facts.known::<Get>();
        let Some(profile) = known.and_then(|known| known.profiles.iter().find(|profile| profile.id == mochi.id)) else {
            return;
        };
        ui.add_enabled_ui(!mochi.thread.is_some_and(|thread| view.shown == Shown::Thread(thread)), |ui| {
            if menu::item(ui, set, icon::LETTER, words.say(OPEN)) {
                orders.push(open(mochi));
            }
        });
        menu::rule(ui, set);
        if menu::item(ui, set, icon::PENCIL_LINE, words.say(RENAME)) {
            let named = Named::Mochi(profile.id, profile.revision);
            orders.push(open(mochi));
            orders.push(Order::Name(named, mochi.name.clone()));
        }
        let pinned = profile.own.pinned == Some(true);
        let (mark, does) = if pinned { (icon::PIN_OFF, UNPIN) } else { (icon::PIN, PIN) };
        if menu::item(ui, set, mark, words.say(does)) {
            orders.push(head::change(profile.id, profile.revision, json!({ "pinned": !pinned })));
        }
        if menu::item(ui, set, icon::SLIDERS, words.say(EDIT)) {
            orders.extend(edit(mochi));
        }
        if mochi.thread.is_some() && profile.own.status != Standing::Archived {
            afresh::item(ui, set, profile.id, orders);
        }
        moves::items(ui, view, profile, orders);
        merge::items(ui, view, profile, orders);
        menu::rule(ui, set);
        head::rests(ui, set, profile, orders);
        menu::rule(ui, set);
        if menu::item(ui, set, icon::COPY, words.say(COPY_PATH)) {
            let who = Who { agent_id: Some(mochi.id), thread_id: None };
            orders.push(Order::ask::<GetBrain>(who, |brain| News::Copy(brain.path)));
        }
        menu::rule(ui, set);
        head::leaves(ui, set, profile, orders);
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

/// What lists the mochis that ask something, and those that said something nobody read: how many there are.
pub struct Way<'a> {
    asks: bool,
    those: Vec<(Seat, &'a Mochi)>,
    said: String,
    word: Arc<Galley>,
    count: Arc<Galley>,
}

/// The ones there are now, among all of them.
pub fn ways<'a>(view: &View, all: &[(Seat, &'a Mochi)]) -> Vec<Way<'a>> {
    let (words, theme) = (view.set.words, view.set.theme);
    let asks = |_: Seat, mochi: &Mochi| matches!(mochi.state, State::Waits | State::Failed);
    let read = |seat: Seat, mochi: &Mochi| view.at(seat).is_some_and(|view| card::unread(&view, mochi) > 0);
    let of = |is: &dyn Fn(Seat, &Mochi) -> bool| {
        all.iter().filter(|(seat, mochi)| is(*seat, mochi)).copied().collect::<Vec<_>>()
    };
    let (to_do, to_read) = (Text("To do", "À traiter"), Text("To read", "À lire"));
    let all = [(true, of(&asks), to_do, ASKS), (false, of(&read), to_read, TO_READ)];
    let some = all.into_iter().filter(|(_, those, ..)| !those.is_empty());
    some.map(|(asks, those, word, [one, many])| {
        let ink = if asks { theme.live } else { theme.foreground };
        Way {
            asks,
            said: if those.len() == 1 { words.say(one).into() } else { words.fill(many, those.len()) },
            word: meta(view.set, words.say(word), Color32::PLACEHOLDER),
            count: view.set.line(those.len().to_string(), Theme::text(Face::Title, TEXT_META, ink), 60.0),
            those,
        }
    })
    .collect()
}

impl Way<'_> {
    pub const TALL: f32 = 24.0;

    pub fn wide(&self) -> f32 {
        28.0 + self.word.size().x + self.count.size().x
    }

    /// Draws it from `left`. Under the pointer it shows them, and a press has them in a menu for the keyboard.
    pub fn show(&self, ui: &Ui, view: &View, left: Pos2, orders: &mut Vec<Order>) {
        let theme = view.set.theme;
        let place = Rect::from_min_size(left - vec2(0.0, Self::TALL / 2.0), vec2(self.wide(), Self::TALL));
        let pressed = press(ui, Id::unique(("mochis", self.asks)), place, &self.said, Look::Bare, theme);
        let dot = if self.asks { theme.live } else { theme.foreground };
        let ink = if pressed.hovered() { theme.foreground } else { theme.muted };
        ui.painter().circle_filled(pos2(left.x + 10.0, left.y), 4.0, dot);
        let at = pos2(left.x + 18.0, left.y - self.word.size().y / 2.0);
        ui.painter().galley(at, self.word.clone(), ink);
        let at = pos2(at.x + self.word.size().x + 4.0, left.y - self.count.size().y / 2.0);
        ui.painter().galley(at, self.count.clone(), dot);
        menu::under(&pressed, |ui| {
            self.each(view, orders, |view, mochi, name, orders| {
                if menu::told(ui, view.set, icon::BOT, name, &self.tells(view, mochi)) {
                    orders.push(open(mochi));
                }
            });
        });
        pressed.on_hover_ui(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.each(view, orders, |view, mochi, name, orders| {
                if glance(ui, view, (mochi, name), &self.tells(view, mochi)) {
                    orders.push(open(mochi));
                    ui.close();
                }
            });
        });
    }

    fn each(&self, view: &View, orders: &mut Vec<Order>, mut draw: impl FnMut(&View, &Mochi, &str, &mut Vec<Order>)) {
        for (seat, mochi) in &self.those {
            view.on(*seat, orders, |view, orders| {
                let several = view.machines.is_several().then(|| view.machines.name(*seat));
                let name = several.map_or_else(|| mochi.name.clone(), |on| format!("{} · {on}", mochi.name));
                draw(view, mochi, &name, orders);
            });
        }
    }

    /// What one of them asks, or how many answers it gave.
    fn tells(&self, view: &View, mochi: &Mochi) -> String {
        if self.asks { card::line(view, mochi).0 } else { view.set.words.new_replies(mochi.unread) }
    }
}

/// One of them, in what the pointer shows. Says whether it was pressed.
fn glance(ui: &mut Ui, view: &View, (mochi, name): (&Mochi, &str), says: &str) -> bool {
    let (set, theme) = (view.set, view.set.theme);
    let place = ui.allocate_response(vec2(GLANCE, 54.0), Sense::hover()).rect;
    let id = Id::unique(("glance", view.seat, mochi.id));
    let pressed = press(ui, id, place, name, Look::Bare, theme);
    let name = set.line(name, Theme::text(Face::Title, TEXT_BODY, theme.foreground), GLANCE - 16.0);
    let says = set.line(says, Theme::text(Face::Text, TEXT_META, theme.muted), GLANCE - 16.0);
    ui.painter().galley(place.min + vec2(8.0, 6.0), name, theme.foreground);
    ui.painter().galley(place.min + vec2(8.0, 27.0), says, theme.muted);
    pressed.clicked()
}
