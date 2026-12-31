//! What follows the last message of a conversation.

use super::{Kind, Scene, Stack, compacts, going, marker, opener::at_work, went};
use crate::{
    agents,
    app::Order,
    asks,
    sheet::{Look, Sheet},
    store::Request,
    texts::Text,
    theme::{Face, TEXT_BODY, Theme},
};
use egui::{Align2, pos2};

const TAKEN: Text = Text("The rest of the conversation was taken back", "La suite de la conversation est retirée");
const PUT_BACK: Text = Text("Put it back", "La remettre");

/// What follows the last message, on both sides of the wave of the turn at work: those it gave work to and what the person
/// just sent, or what the turn is at when it has no wave, then what waits on them and what they took back. `phase` is what
/// an agent that does nothing yet is at. Also says how far down what was just sent begins.
pub fn tail(scene: &Scene, phase: Option<&str>) -> ([Stack; 2], f32) {
    let Scene { set, store, open, width, .. } = *scene;
    let [mut goes, mut waits] = <[Stack; 2]>::default();
    agents::put(scene, open.messages.len(), &mut goes);
    let begins = goes.under(&going(set, &store.going, width, false));
    if let Some(since) = open.running().and_then(|turn| compacts::since(store, open, turn)) {
        goes.put(Kind::Event, &compacts::goes_on(set, since, width));
    }
    if !scene.wave {
        goes.put(Kind::Foot, &at_work(scene, phase));
    }
    // The one that was asked first is on top.
    for asked in store.requests.iter().rev().filter(|asked| store.is_under(asked.thread(), open.thread)) {
        let card = match asked {
            Request::Permission(asked) => {
                let of = store.thread(asked.thread_id).filter(|of| of.id != open.thread);
                asks::permission(set, asked, of, width)
            }
            Request::Window(thread, asked) => {
                let agent = store.thread(*thread).map_or("", |thread| store.agent(&thread.provider_id));
                asks::window(set, agent, *thread, asked, width)
            }
            Request::Question(_) => continue,
        };
        waits.put(Kind::Card, &card);
    }
    for change in [compacts::next(scene), went::pending(scene), marker::pending(scene)].into_iter().flatten() {
        waits.put(Kind::Event, &change);
    }
    if let Some(back) = open.taken {
        let said = set.line(set.words.say(TAKEN), Theme::text(Face::Text, TEXT_BODY, set.theme.suggestion), width);
        let mut sheet = Sheet::default();
        let right = said.size().x + 130.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(0.0, 14.0), said);
        sheet.button(set, right, 14.0, set.words.say(PUT_BACK), Look::Bare, Order::PutBack(back));
        waits.put(Kind::Event, &sheet);
    }
    ([goes, waits], begins)
}
