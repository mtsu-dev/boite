//! What follows the last message of a conversation.

use super::{APART, GAP, IN, NAME, Scene, going, marker, opener::at_work, went};
use crate::{
    agents,
    app::Order,
    asks,
    sheet::{Look, Sheet},
    store::{Message, Request},
    texts::Text,
    theme::{Face, TEXT_BODY, Theme},
};
use api::messages::{Part, Role, ToolStatus};
use egui::{Align2, pos2, vec2};

const TAKEN: Text = Text("The rest of the conversation was taken back", "La suite de la conversation est retirée");
const PUT_BACK: Text = Text("Put it back", "La remettre");

/// Whether all that an answer shows yet is a call that waits for the person: their card says it.
fn only_waits(scene: &Scene, message: &Message) -> bool {
    let asks = |part: &Part| matches!(part, Part::Permission { decision: None, .. });
    let left = scene.shapes.left(message.head.id);
    let mut shown = message.parts.iter().enumerate().filter(|(index, _)| !left.contains(index));
    message.parts.iter().any(asks)
        && shown.all(|(_, part)| asks(part) || matches!(part, Part::Tool(call) if call.status == ToolStatus::Running))
}

/// What follows the last message: those at work, since when the turn goes on, what waits on the person, and what they
/// took back. `phase` is what an agent that does nothing yet is at. Also says how far down what was just sent begins.
pub fn tail(scene: &Scene, phase: Option<&str>) -> (Sheet, f32) {
    let Scene { set, store, open, width, .. } = *scene;
    let mut sheet = Sheet::default();
    agents::put(scene, open.messages.len(), &mut sheet, (GAP, APART));
    let begins = sheet.size.y;
    if !store.going.is_empty() {
        sheet.place(&going(set, &store.going, (width, scene.wave), false), vec2(0.0, begins));
    }
    if !scene.wave {
        at_work(scene, phase, &mut sheet);
    }
    // Under a prompt, what waits stands where an answer would.
    let first =
        open.messages.last().is_some_and(|last| last.head.role == Role::User || only_waits(scene, last)) && !scene.wave;
    let over = if first { NAME + GAP - 9.0 } else { 0.0 };
    // The one that was asked first is on top.
    for asked in store.requests.iter().rev().filter(|asked| store.is_under(asked.thread(), open.thread)) {
        let card = match asked {
            Request::Permission(asked) => {
                let of = store.thread(asked.thread_id).filter(|of| of.id != open.thread);
                asks::permission(set, asked, of, width - IN)
            }
            Request::Window(thread, asked) => {
                let agent = store.thread(*thread).map_or("", |thread| store.agent(&thread.provider_id));
                asks::window(set, agent, *thread, asked, width - IN)
            }
            Request::Question(_) => continue,
        };
        let top = if sheet.size.y > 0.0 { sheet.size.y } else { over };
        sheet.place(&card, vec2(IN, top));
        sheet.size.y += 12.0;
    }
    for change in [went::pending(scene), marker::pending(scene)].into_iter().flatten() {
        let top = sheet.size.y + marker::OVER;
        sheet.place(&change, vec2(0.0, top));
        sheet.size.y += 8.0;
    }
    if let Some(back) = open.taken {
        let middle = sheet.size.y + 16.0;
        let said = set.line(set.words.say(TAKEN), Theme::text(Face::Text, TEXT_BODY, set.theme.suggestion), width);
        let right = said.size().x + 40.0 + 90.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(0.0, middle), said);
        sheet.button(set, right, middle, set.words.say(PUT_BACK), Look::Bare, Order::PutBack(back));
        sheet.size.y += 16.0;
    }
    (sheet, begins)
}
