//! What follows the last message of a conversation.

use super::{GAP, IN, NAME, Scene, marker, together, went};
use crate::{
    agents,
    app::Order,
    asks,
    sheet::{Look, Sheet, meta},
    store::{Message, Request},
    texts::Text,
    theme::{Face, TEXT_BODY, Theme},
    tool,
};
use api::messages::{Part, Role, ToolStatus};
use egui::{Align2, pos2, vec2};

const TAKEN: Text = Text("The rest of the conversation was taken back", "La suite de la conversation est retirée");
const PUT_BACK: Text = Text("Put it back", "La remettre");
const WORKING: Text = Text("Working for", "Travaille depuis");

/// Whether all that an answer holds yet is a call that waits for the person: their card says it.
fn only_waits(message: &Message) -> bool {
    let asks = |part: &Part| matches!(part, Part::Permission { decision: None, .. });
    message.parts.iter().any(asks)
        && message
            .parts
            .iter()
            .all(|part| asks(part) || matches!(part, Part::Tool(call) if call.status == ToolStatus::Running))
}

/// What follows the last message: those at work, since when the turn goes on, what waits on the person, and what they
/// took back. `phase` is what an agent that does nothing yet is at.
pub fn tail(scene: &Scene, phase: Option<&str>) -> Sheet {
    let Scene { set, store, open, width, .. } = *scene;
    let mut sheet = Sheet::default();
    let began = scene.team.and_then(|team| Some((team, agents::at(team)?)));
    if let Some((team, at)) = began
        && open.messages.iter().all(|message| message.head.created_at.0 <= at.0)
    {
        together(scene, team, &mut sheet);
    }
    let runs =
        |message: &Message| message.parts.iter().any(|part| matches!(part, Part::Tool(call) if tool::runs(call)));
    // The card of a key says it all while it waits.
    let lends = store.secrets.iter().any(|asked| asked.thread_id == open.thread);
    let turn = open.running().filter(|_| !scene.wave && !lends && !open.waits());
    if let Some((turn, from)) = turn.and_then(|turn| Some((turn, turn.started_at?)))
        && !open.messages.iter().any(|message| message.head.turn_id == turn.id && runs(message))
    {
        let middle = sheet.size.y + 10.0;
        let said = meta(set, phase.unwrap_or(set.words.say(WORKING)), set.theme.muted);
        let right = IN + said.size().x + 4.0;
        sheet.mark(Align2::LEFT_CENTER, pos2(IN, middle), said);
        sheet.clock(set, Align2::LEFT_CENTER, pos2(right, middle), from, false);
        sheet.size.y += GAP;
    }
    // Under a prompt, what waits stands where an answer would.
    let first =
        open.messages.last().is_some_and(|last| last.head.role == Role::User || only_waits(last)) && !scene.wave;
    let over = if first { NAME + GAP - 9.0 } else { 0.0 };
    // The one that was asked first is on top.
    for asked in store.requests.iter().rev().filter(|asked| store.root(asked.thread()) == open.thread) {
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
    sheet
}
