//! Conversations for the tests of how one shows, told in a few words.

use super::{
    Laid, Scene,
    folded::{How, Shape, Shapes},
    hidden::Reads,
    lay,
};
use crate::{
    runs::Fold,
    sheet::{Setter, Sheet},
    store::{Conversation, Message, Store},
    theme::{RADIUS_BUBBLE, Theme},
    words::Words,
};
use api::{
    AccountId, MessageId, ThreadId, TurnId,
    messages::{MessageState, Part},
    turns::{Turn, TurnStatus},
};
use egui::{Context, CornerRadius, Id, Pos2, RawInput, Shape as Drawn};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

pub(super) const MOCHI: Reads = Reads { mochi: true, grouped: true };
pub(super) const AGENT: Reads = Reads { mochi: false, grouped: true };

pub struct Talk {
    thread: ThreadId,
    ids: HashMap<String, TurnId>,
    pub turns: Vec<Turn>,
    pub messages: Vec<Message>,
}

pub fn text(said: &str) -> Value {
    json!({ "type": "text", "text": said })
}

pub fn call(id: &str) -> Value {
    json!({ "type": "tool", "toolId": id, "name": "Bash", "input": { "command": "ls" }, "output": "", "status": "done" })
}

pub(super) fn compaction(pre: Option<u64>, post: Option<u64>) -> Value {
    json!({ "type": "compaction", "trigger": "auto", "preTokens": pre, "postTokens": post })
}

fn merged(mut whole: Value, more: &Value) -> Value {
    for (key, value) in more.as_object().into_iter().flatten() {
        whole[key] = value.clone();
    }
    whole
}

impl Default for Talk {
    fn default() -> Self {
        Self { thread: ThreadId::new(), ids: HashMap::new(), turns: vec![], messages: vec![] }
    }
}

impl Talk {
    pub fn id(&self, turn: &str) -> TurnId {
        self.ids[turn]
    }

    /// A turn that is done, but for what is told of it. What it was for goes into its execution.
    pub fn turn(mut self, name: &str, operation: Option<&str>, more: &Value) -> Self {
        let id = *self.ids.entry(name.into()).or_insert_with(TurnId::new);
        let execution = json!({
            "providerId": "echo", "accountId": AccountId::new(), "model": null, "effort": null, "speed": null,
            "permissionMode": "default", "sessionId": null, "sessionGeneration": 0, "selectionVersion": 0,
            "operation": operation,
        });
        let turn = json!({
            "id": id, "threadId": self.thread, "status": "done", "queuedAt": self.turns.len(), "startedAt": 0,
            "finishedAt": 180_000, "usage": null, "error": null,
            "execution": merged(execution, more.get("execution").unwrap_or(&Value::Null)),
        });
        let mut more = more.clone();
        more.as_object_mut().into_iter().for_each(|more| drop(more.remove("execution")));
        self.turns.push(serde_json::from_value(merged(turn, &more)).unwrap());
        self
    }

    pub fn says(mut self, turn: &str, role: &str, at: i64, parts: &[Value]) -> Self {
        let turn = *self.ids.entry(turn.into()).or_insert_with(TurnId::new);
        let message = json!({
            "id": MessageId::new(), "threadId": self.thread, "turnId": turn, "role": role, "state": "complete",
            "createdAt": at, "parts": parts,
        });
        self.messages.push(serde_json::from_value::<api::messages::Message>(message).unwrap().into());
        self
    }

    /// Its last turn is at work, and writes its last message.
    pub fn at_work(mut self) -> Self {
        self.turns.last_mut().into_iter().for_each(|turn| {
            (turn.status, turn.finished_at) = (TurnStatus::Running, None);
        });
        self.messages.last_mut().into_iter().for_each(|last| last.head.state = MessageState::Streaming);
        self
    }

    pub fn open(self) -> Conversation {
        Conversation::holding(self.thread, self.messages, self.turns)
    }
}

pub(super) fn shapes(open: &Conversation, reads: Reads, folds: &[Fold]) -> Shapes {
    let folds: HashSet<_> = folds.iter().copied().collect();
    Shapes::of(open, &How { reads, folds: &folds, pass: None, wave: false }, Shapes::default())
}

/// What each message still shows: its texts, its calls by their names, and the kinds of its other parts.
pub(super) fn shown(open: &Conversation, shapes: &Shapes) -> Vec<Vec<String>> {
    let messages = open.messages.iter().enumerate().filter(|(item, _)| shapes.shows(*item));
    let part = |part: &Part| match part {
        Part::Text(text) => text.text.clone(),
        Part::Tool(call) => call.tool_id.clone(),
        part => serde_json::to_value(part).unwrap()["type"].as_str().unwrap().into(),
    };
    let parts = messages.map(|(item, message)| {
        let parts = message.parts.iter().enumerate().filter(|(index, _)| shapes.draws(open, item, *index));
        parts.map(|(_, known)| part(known)).collect()
    });
    parts.collect()
}

/// The texts that something of a conversation puts on the screen.
pub fn painted(open: &Conversation, lay: impl Fn(&Scene) -> Sheet) -> Vec<String> {
    drawn(open, AGENT, &[], lay).iter().filter_map(|shape| words(shape).map(|(_, said)| said)).collect()
}

/// The words of its last message from top to bottom, without the icons, while these lines are open.
pub fn told(open: &Conversation, lines: &[Fold]) -> Vec<String> {
    told_by(open, open.messages.len() - 1, lines, &mut Laid::default())
}

/// The same for any message, with what was laid out of it before.
pub(super) fn told_by(open: &Conversation, item: usize, lines: &[Fold], laid: &mut Laid) -> Vec<String> {
    let laid = RefCell::new(laid);
    let shapes = drawn(open, AGENT, lines, |scene| lay(scene, item, Shape::Whole, &mut laid.borrow_mut()));
    let is_icon = |said: &str| said.chars().all(|letter| ('\u{e000}'..='\u{f8ff}').contains(&letter));
    let line = |shape: &Drawn| match shape {
        Drawn::Text(text) if !is_icon(text.galley.text()) => {
            let middle = text.pos.y + text.galley.size().y / 2.0;
            Some(((middle.round() as i32, text.pos.x as i32), text.galley.text().to_string()))
        }
        _ => None,
    };
    let mut said: Vec<_> = shapes.iter().filter_map(line).collect();
    said.sort();
    said.into_iter().map(|(_, said)| said).collect()
}

/// What a conversation says in the bubble of an answer, while these lines are open.
pub(super) fn framed(open: &Conversation, reads: Reads, lines: &[Fold]) -> Vec<String> {
    let shapes = shapes(open, reads, lines);
    let mut framed = Vec::new();
    for item in (0..open.messages.len()).filter(|item| shapes.shows(*item)) {
        let shapes = drawn(open, reads, lines, |scene| lay(scene, item, Shape::Whole, &mut Laid::default()));
        let corners = CornerRadius { sw: 6, ..CornerRadius::same(RADIUS_BUBBLE) };
        let bubble = |shape: &Drawn| match shape {
            Drawn::Rect(shape) if shape.corner_radius == corners => Some(shape.rect),
            _ => None,
        };
        let bubbles: Vec<_> = shapes.iter().filter_map(bubble).collect();
        let is_framed = |at: Pos2| bubbles.iter().any(|bubble| bubble.contains(at));
        framed.extend(shapes.iter().filter_map(words).filter(|(at, _)| is_framed(*at)).map(|(_, said)| said));
    }
    framed
}

fn words(shape: &Drawn) -> Option<(Pos2, String)> {
    let Drawn::Text(text) = shape else { return None };
    Some((text.pos, text.galley.text().to_string()))
}

fn drawn(open: &Conversation, reads: Reads, lines: &[Fold], lay: impl Fn(&Scene) -> Sheet) -> Vec<Drawn> {
    let (ctx, store, shapes) = (Context::default(), Store::default(), shapes(open, reads, lines));
    let folds: HashSet<_> = lines.iter().copied().collect();
    Theme::install(&ctx);
    let mut frame = ctx.run_ui(RawInput::default(), |ui| {
        let set = &Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: Words::of("en") };
        let (store, shapes, folds) = (&store, &shapes, &folds);
        let (width, parent, wave, cards, failed, unread) = (640.0, None, false, &[][..], None, None);
        let scene = Scene { set, store, open, width, parent, folds, shapes, wave, cards, failed, unread };
        lay(&scene).draw(ui, Id::unique("painted"), Pos2::ZERO, &mut Vec::new());
    });
    frame.textures_delta.clear();
    frame.shapes.into_iter().map(|shape| shape.shape).collect()
}
