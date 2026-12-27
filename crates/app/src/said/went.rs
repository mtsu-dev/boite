//! Where a conversation went and came from: a move, another conversation that it began or that began it, a new session
//! of a mochi, and the times its cache was kept warm.

use super::{APART, GAP, Scene, line::Line, marker::note};
use crate::{
    app::{Order, Shown},
    markdown,
    runs::Fold,
    sheet::{Look, Sheet},
    store::{Message, Store},
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    web::points,
};
use api::{
    ThreadId,
    agent::ThreadLink,
    messages::{Part, Role},
    moves::Notice,
    threads::Thread,
    turns::TurnStatus,
};
use egui::{Align2, Color32, Rect, pos2, vec2};
use serde::de::DeserializeOwned;

const TOLD: Text = Text("Move explained to the agent", "Déplacement expliqué à l'agent");
const TO_TELL: Text = Text(
    "Moved to {} · the agent will be told with your next message",
    "Déplacé vers {} · l'agent sera prévenu à votre prochain message",
);
const BY_AGENT: Text = Text("Moved by the agent to {}", "Déplacé par l'agent vers {}");
const BEGAN: Text = Text("The agent started {}", "L'agent a lancé {}");
const BEGAN_IN: Text = Text("The agent started {} in {project}", "L'agent a lancé {} dans {project}");
const SENT_BY: Text = Text("Sent by the agent of", "Envoyé par l'agent de");
const GIVEN_BY: Text = Text("Given by", "Confié par");
const SESSION: Text = Text("New session, requested by you", "Nouvelle session, demandée par vous");
const SESSION_BY: Text = Text("New session, requested by {}", "Nouvelle session, demandée par {}");
const NOTE: Text = Text("Handoff note", "Note de passation");
const WARM: Text = Text("Prompt cache kept warm", "Cache de prompt gardé au chaud");
const WARM_TIMES: Text = Text("Prompt cache kept warm {} times", "Cache de prompt gardé au chaud {} fois");
const WARMS: Text = Text("Keeping the prompt cache warm", "Cache de prompt en cours de relance");

/// What a text of a message carries under this name.
fn carried<T: DeserializeOwned>(message: &Message, name: &str) -> Option<T> {
    message.parts.iter().find_map(|part| match part {
        Part::Text(text) => serde_json::from_value(text.more.get(name)?.clone()).ok(),
        _ => None,
    })
}

fn is_there(store: &Store, id: ThreadId) -> bool {
    store.thread(id).is_some()
}

/// The project of a conversation, and its machine when that is another one.
fn place(link: &ThreadLink) -> Option<String> {
    let known = [&link.project, &link.machine].into_iter().flatten().map(String::as_str).collect::<Vec<_>>();
    (!known.is_empty()).then(|| known.join(" · "))
}

/// A line of the core about the conversation itself, in the place of its words.
pub(super) fn line(scene: &Scene, message: &Message) -> Option<Sheet> {
    let Scene { set, store, width, .. } = *scene;
    if message.head.role != Role::System {
        return None;
    }
    let (words, mut ink) = (set.words, set.theme.muted);
    let mut line = Line::new(set);
    let (mark, said, told) = if let Some(moved) = carried::<Notice>(message, "moved") {
        (icon::FOLDER, words.fill(BY_AGENT, &moved.to.name), None)
    } else if let Some(link) = carried::<ThreadLink>(message, "started") {
        line.goes = is_there(store, link.thread_id).then(|| Order::Show(Shown::Thread(link.thread_id)));
        let said = match place(&link) {
            Some(place) => words.say(BEGAN_IN).replace("{project}", &place),
            None => words.say(BEGAN).into(),
        };
        (icon::MESSAGES, said.replace("{}", &link.title), None)
    } else {
        let fresh = carried::<serde_json::Value>(message, "newConversation")?;
        ink = set.theme.accent_text;
        let mochi = store.mochis.iter().find(|mochi| mochi.thread == Some(message.head.thread_id));
        let said = match mochi.filter(|_| fresh["by"] != "user") {
            Some(mochi) => words.fill(SESSION_BY, &mochi.name),
            None => words.say(SESSION).into(),
        };
        (
            icon::MESSAGE_PLUS,
            said,
            fresh["note"].as_str().map(|note| note.trim().to_string()).filter(|note| !note.is_empty()),
        )
    };
    line.icon(0.0, mark, set.theme.accent_text);
    line.clip(6.0, &said, ink, width - 160.0);
    if told.is_some() {
        line.words(6.0, &format!("\u{b7} {}", words.say(NOTE)), set.theme.foreground);
    }
    let fold = Fold::Moved(message.head.id);
    let open = told.is_some() && scene.folds.contains(&fold);
    let mut sheet = line.ruled(width, &said, told.as_ref().map(|_| (open, fold)));
    if let Some(told) = told.filter(|_| open) {
        note(set, &mut sheet, &told, width);
    }
    sheet.size.y += GAP;
    Some(sheet)
}

/// A move whose agent was told, or `comes` to be.
fn moved(scene: &Scene, notice: &Notice, fold: Fold, comes: bool) -> Sheet {
    let Scene { set, width, .. } = *scene;
    let said = if comes { set.words.fill(TO_TELL, &notice.to.name) } else { set.words.say(TOLD).into() };
    let ink = if comes { set.theme.muted } else { set.theme.accent_text };
    let mut line = Line::new(set);
    line.comes = comes;
    line.icon(0.0, icon::FOLDER, ink);
    line.clip(6.0, &said, ink, width - 60.0);
    let open = scene.folds.contains(&fold);
    let mut sheet = line.ruled(width, &said, Some((open, fold)));
    if open {
        note(set, &mut sheet, notice.note.trim(), width);
    }
    sheet
}

/// What the agent hears of the last move, with the next prompt.
pub(super) fn pending(scene: &Scene) -> Option<Sheet> {
    let thread = scene.store.thread(scene.open.thread)?;
    Some(moved(scene, thread.move_note.as_ref()?, Fold::Moving(thread.id), true))
}

/// What the agent was told of a move, over the prompt that said it.
pub(super) fn told(scene: &Scene, message: &Message, under: Sheet) -> Sheet {
    let Some(notice) = carried::<Notice>(message, "moved") else { return under };
    let mut sheet = moved(scene, &notice, Fold::Moved(message.head.id), false);
    let top = sheet.size.y + GAP;
    sheet.place(&under, vec2(0.0, top));
    sheet.size.y = top + under.size.y;
    sheet
}

/// How many times in a row the cache was kept warm, on a line.
pub(super) fn warm(scene: &Scene, message: &Message, times: usize) -> Sheet {
    let Scene { set, open, width, .. } = *scene;
    let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id);
    let said = match turn.map(|turn| turn.status) {
        Some(TurnStatus::Queued | TurnStatus::Running) => set.words.say(WARMS).into(),
        _ if times > 1 => set.words.fill(WARM_TIMES, times),
        _ => set.words.say(WARM).to_string(),
    };
    let mut line = Line::new(set);
    line.icon(0.0, icon::CLOCK, set.theme.subtle);
    line.words(6.0, &said, set.theme.subtle);
    let mut sheet = Sheet::default();
    let left = ((width - line.right) / 2.0).max(0.0);
    line.put(&mut sheet, left, &said, None);
    sheet.size = vec2(width, super::line::TALL + GAP);
    sheet
}

/// The work that a conversation gave, or a prompt that its agent wrote.
pub(super) fn given(scene: &Scene, message: &Message, parent: Option<&Thread>) -> Option<Sheet> {
    let texts = message.parts.iter().filter_map(|part| if let Part::Text(text) = part { Some(text) } else { None });
    if let Some(parent) = parent {
        let words = texts.map(|text| &*text.text).collect::<Vec<_>>().join("\n");
        // What the core tells every subagent comes first, and is not the work.
        let work = words.split_once("supplied as JSON data:\n").and_then(|(_, work)| serde_json::from_str(work).ok());
        let from = (GIVEN_BY, parent.id, &*parent.title, None);
        return Some(entrusted(scene, message, from, &work.unwrap_or(words)));
    }
    let link = carried::<ThreadLink>(message, "startedBy").filter(|_| message.head.role == Role::User)?;
    let words = texts.map(points::shown).collect::<Vec<_>>().join("\n");
    Some(entrusted(scene, message, (SENT_BY, link.thread_id, &*link.title, place(&link)), &words))
}

/// Who gave the work, and the work itself: nobody said it here, so it is no bubble.
fn entrusted(
    scene: &Scene,
    message: &Message,
    (lead, from, title, place): (Text, ThreadId, &str, Option<String>),
    work: &str,
) -> Sheet {
    let Scene { set, width, .. } = *scene;
    let theme = set.theme;
    let mut sheet = Sheet::default();
    let text = |face, ink| Theme::text(face, TEXT_BODY, ink);
    let lead = set.line(set.words.say(lead), text(Face::Text, theme.foreground), width);
    let name = set.line(title, text(Face::Title, theme.foreground), width - lead.size().x - 120.0);
    let time = set.words.moment(message.head.created_at);
    sheet.mark(Align2::CENTER_CENTER, pos2(8.0, 14.0), set.icon(icon::TEAM, 16.0, theme.suggestion));
    let time = [place, Some(time)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let place = Rect::from_min_size(pos2(30.0 + lead.size().x, 4.0), name.size());
    let time = set.line(time, Theme::text(Face::Text, TEXT_META, theme.suggestion), width - place.right() - 9.0);
    sheet.text(pos2(25.0, 14.0 - lead.size().y / 2.0), lead);
    sheet.mark(Align2::LEFT_CENTER, pos2(place.right() + 9.0, 14.0), time);
    if is_there(scene.store, from) {
        sheet.press(place, title, Look::Link, Order::Show(Shown::Thread(from)));
    }
    sheet.mark(Align2::LEFT_CENTER, pos2(place.left(), 14.0), name);
    let task = markdown::prose(set, work, width - 32.0, theme.foreground, &mut Vec::new());
    let card = Rect::from_min_size(pos2(0.0, 42.0), vec2(width, task.size.y + 24.0));
    sheet.fill(card, RADIUS_LG, theme.card, Color32::TRANSPARENT);
    sheet.place(&task, vec2(16.0, card.top() + 12.0));
    sheet.size = vec2(width, card.bottom() + APART);
    sheet
}
