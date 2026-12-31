//! A turn that only makes room: the agent sums up what was said before it. It asks and answers nothing, so none of it
//! shows but a line across the conversation: that it goes on, then what came of it.

use super::{Kind, Scene, Stack, apart::divider};
use crate::{
    sheet::{Setter, Sheet},
    store::{Conversation, Message, Store},
    texts::Text,
    theme::{Face, TEXT_META, Theme},
};
use api::{
    Time,
    messages::{Part, Role},
    threads::Phase,
    turns::{Operation, Turn, TurnStatus},
};
use egui::{Align2, Color32, Rect, pos2, vec2};

const GOES_ON: Text =
    Text("Summarizing older messages to make room", "Résumé des anciens messages pour faire de la place");
const NEXT: Text = Text(
    "Older messages will be summarized next, to make room",
    "Les anciens messages seront ensuite résumés, pour faire de la place",
);
const DONE: Text = Text("Older messages summarized to make room", "Anciens messages résumés pour faire de la place");
const STOPPED: Text = Text("The summary of older messages was stopped", "Le résumé des anciens messages a été arrêté");
const FROM_TO: Text = Text(
    "Older messages summarized to make room, {} to {to} tokens",
    "Anciens messages résumés pour faire de la place, de {} à {to} jetons",
);
const FROM: Text = Text(
    "Older messages summarized to make room, from {} tokens",
    "Anciens messages résumés pour faire de la place, depuis {} jetons",
);
/// What a clock takes at most, and what is between it and the words before it.
const CLOCK: f32 = 52.0;
const APART: f32 = 8.0;

/// Whether that is all that a turn does.
pub fn is_one(turn: &Turn) -> bool {
    turn.execution.operation == Some(Operation::Compact)
}

/// Since when a turn is at it: from its beginning for one that does nothing else, until what came of it stands there.
pub(super) fn since(store: &Store, open: &Conversation, turn: &Turn) -> Option<Time> {
    if is_one(turn) {
        return turn.started_at.filter(|_| !says(open, turn, |part| matches!(part, Part::Compaction { .. })));
    }
    let progress = store.thread(turn.thread_id)?.progress.as_ref()?;
    (progress.phase == Phase::Compacting && progress.turn_id == turn.id).then_some(progress.since)
}

/// Whether one has yet to begin: its agent may be on its way to another version.
pub(super) fn waits(open: &Conversation) -> bool {
    open.turns.iter().any(|turn| is_one(turn) && turn.status == TurnStatus::Queued)
}

/// The line of one that has yet to begin.
pub(super) fn next(scene: &Scene) -> Option<Sheet> {
    waits(scene.open).then(|| divider(scene.set, scene.set.words.say(NEXT), scene.width))
}

/// The line of one that goes on.
pub(super) fn goes_on(set: &Setter, since: Time, width: f32) -> Sheet {
    let ink = set.theme.muted;
    let said = set.line(set.words.say(GOES_ON), Theme::text(Face::Text, TEXT_META, ink), width - CLOCK - 60.0);
    let (middle, wide) = (12.0, said.size().x + APART + CLOCK);
    let room = (width - wide) / 2.0 - 14.0;
    let mut sheet = Sheet::default();
    for left in [0.0, width - room] {
        let line = Rect::from_min_size(pos2(left, middle), vec2(room, 1.0));
        sheet.fill(line, 0, set.theme.border, Color32::TRANSPARENT);
    }
    let left = room + 14.0;
    let right = left + said.size().x + APART;
    sheet.note(pos2(left, middle - said.size().y / 2.0), said);
    sheet.clock(set, Align2::LEFT_CENTER, pos2(right, middle), since, false);
    sheet.size = vec2(width, middle * 2.0);
    sheet
}

/// The line of one that is over, with how much was there and how much is left when its agent says so.
pub(super) fn made(set: &Setter, tokens: [Option<u64>; 2], width: f32) -> Sheet {
    let said = match tokens.map(|count| count.map(|count| set.words.short(count))) {
        [Some(pre), Some(post)] => set.words.fill(FROM_TO, pre).replace("{to}", &post),
        [Some(pre), None] => set.words.fill(FROM, pre),
        _ => set.words.say(DONE).into(),
    };
    divider(set, &said, width)
}

/// Whether a message is what the core wrote to have it done, as the agent reads it.
pub(super) fn is_asked(message: &Message) -> bool {
    message.head.role == Role::System
}

/// Whether the agent said such a thing in one.
fn says(open: &Conversation, turn: &Turn, what: impl Fn(&Part) -> bool) -> bool {
    let its = open.messages.iter().filter(|message| message.head.turn_id == turn.id && !is_asked(message));
    its.flat_map(|message| &message.parts).any(what)
}

/// Whether nothing else says what came of one: what was asked for stands for it then.
pub(super) fn is_silent(open: &Conversation, turn: &Turn) -> bool {
    // Some agents only say in words that it is done.
    let tells = |part: &Part| matches!(part, Part::Compaction { .. } | Part::Notice { .. } | Part::Error { .. });
    turn.finished_at.is_some() && !says(open, turn, tells)
}

/// What came of one that says nothing itself. Why it failed is on the card of its turn.
pub(super) fn ended(scene: &Scene, message: &Message) -> Stack {
    let turn = scene.open.turns.iter().find(|turn| turn.id == message.head.turn_id);
    let (set, width) = (scene.set, scene.width);
    match turn.map(|turn| turn.status) {
        Some(TurnStatus::Done) => Stack::of(Kind::Event, made(set, [None; 2], width)),
        Some(TurnStatus::Stopped) => Stack::of(Kind::Event, divider(set, set.words.say(STOPPED), width)),
        _ => Stack::default(),
    }
}
