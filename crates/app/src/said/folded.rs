//! What folds into one line of a conversation: attempts that failed one after the other, and the times an agent woke and
//! had nothing for the person.

use super::Scene;
use crate::{
    runs::{self, Fold},
    sheet::{Setter, Sheet},
    store::{Conversation, Message},
    texts::Text,
    theme::icon,
    times::local,
};
use api::{
    messages::{MessageState, Part, Role, ToolStatus},
    turns::{Operation, Turn, TurnStatus},
};
use egui::{Vec2, vec2};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

const CHECKED: Text = Text("Checked: {}", "Vérifié\u{a0}: {}");
const SUMMARIZED: Text = Text("older messages summarized", "anciens messages résumés");
const SUMMARIZED_TO: Text = Text("summarized {} → {to}", "résumé {} → {to}");
const CHECKED_TIMES: Text = Text("Checked {} times: {why}", "Vérifié {} fois\u{a0}: {why}");

/// How a message shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Whole,
    /// Another line stands for it.
    Gone,
    /// The last of the attempts that failed, from this item on.
    Failed(usize),
    /// The last of the times in a row that its cache was kept warm, which stands for that many.
    Warm(usize),
    /// The first of a time that the agent woke for nothing.
    Quiet {
        /// How many of them say the same from this one on, and the first item of the last.
        series: Option<(usize, usize)>,
        /// It has its own line, under the one of the series when that is open.
        own: bool,
        /// It shows under its line.
        open: bool,
    },
}

/// How each message shows.
pub fn shapes(open: &Conversation, folds: &HashSet<Fold>) -> Vec<Shape> {
    let mut shapes = vec![Shape::Whole; open.messages.len()];
    let mut at = 0;
    while at < shapes.len() {
        match failures(open, at) {
            Some(end) => {
                shapes[at..end - 1].fill(Shape::Gone);
                shapes[end - 1] = Shape::Failed(at);
                at = end;
            }
            None => at += 1,
        }
    }
    let quiet = quiet(open);
    for same in quiet.chunk_by(|one, next| one.items.end == next.items.start && one.key == next.key) {
        let first = &open.messages[same[0].items.start];
        let last = same[same.len() - 1].items.start;
        let series = (same.len() > 1).then_some((same.len(), last));
        let unfolded = series.is_none() || folds.contains(&Fold::Series(first.head.turn_id));
        for (nth, Wake { items, .. }) in same.iter().enumerate() {
            let own = unfolded && folds.contains(&Fold::Quiet(open.messages[items.start].head.turn_id));
            shapes[items.clone()].fill(if own { Shape::Whole } else { Shape::Gone });
            if unfolded || nth == 0 {
                let series = series.filter(|_| nth == 0);
                shapes[items.start] = Shape::Quiet { series, own: unfolded, open: own };
            }
        }
    }
    warm(open, &mut shapes);
    shapes
}

/// A turn that only keeps the cache warm is a line, and several in a row are one.
fn warm(open: &Conversation, shapes: &mut [Shape]) {
    let warms = open.turns.iter().filter(|turn| turn.execution.operation == Some(Operation::Keepalive));
    let warms: HashSet<_> = warms.map(|turn| turn.id).collect();
    let (mut times, mut stood, mut turn) = (0, None, None);
    for (at, message) in open.messages.iter().enumerate() {
        let id = message.head.turn_id;
        if !warms.contains(&id) {
            (times, stood) = (0, None);
            continue;
        }
        shapes[at] = Shape::Gone;
        if turn.replace(id) != Some(id) {
            times += 1;
            stood.replace(at).into_iter().for_each(|before| shapes[before] = Shape::Gone);
            shapes[at] = Shape::Warm(times);
        }
    }
}

/// What is to be opened for a message to show.
pub fn over(open: &Conversation, item: usize) -> Vec<Fold> {
    let turn = open.messages[item].head.turn_id;
    let shapes = shapes(open, &HashSet::new());
    let before = shapes[..=item].iter().rposition(|shape| *shape != Shape::Gone).unwrap_or(item);
    match shapes[before] {
        Shape::Quiet { series: Some(_), .. } => {
            vec![Fold::Series(open.messages[before].head.turn_id), Fold::Quiet(turn)]
        }
        Shape::Quiet { .. } => vec![Fold::Quiet(turn)],
        _ => Vec::new(),
    }
}

/// The end of the attempts that failed from an item on, when there are several: each may come after what woke the agent.
fn failures(open: &Conversation, from: usize) -> Option<usize> {
    let (mut attempts, mut at) = (0, from);
    while let Some(first) = open.messages.get(at) {
        let wakes = woke(first);
        let Some(error) = open.messages.get(at + usize::from(wakes)) else { break };
        let day = |message: &Message| local(message.head.created_at).date_naive();
        // A new day is written over the first message of it.
        let parted = at > from && day(first) != day(&open.messages[at - 1]) || day(first) != day(error);
        if !failed(open, error) || wakes && first.head.turn_id != error.head.turn_id || parted {
            break;
        }
        at += 1 + usize::from(wakes);
        attempts += 1;
    }
    (attempts > 1).then_some(at)
}

/// A line of the core that says what woke the agent.
fn woke(message: &Message) -> bool {
    message.head.role == Role::System
        && !message.parts.is_empty()
        && message
            .parts
            .iter()
            .all(|part| matches!(part, Part::Text(text) if !MOVES.iter().any(|key| text.more.contains_key(*key))))
}

/// What a text carries when it says where a conversation went or came from.
const MOVES: [&str; 3] = ["moved", "newConversation", "started"];

/// An attempt that ended before the agent said or did anything.
fn failed(open: &Conversation, message: &Message) -> bool {
    let told = |part: &&Part| matches!(part, Part::Error { .. });
    let empty = |part: &Part| matches!(part, Part::Text(text) if text.text.trim().is_empty());
    message.head.role == Role::Assistant
        && !message.streams()
        && message.parts.iter().all(|part| told(&part) || empty(part))
        && (message.parts.iter().any(|part| told(&part)) || cause(open, message).is_some())
}

/// Why the turn of a message failed.
fn cause<'a>(open: &'a Conversation, message: &Message) -> Option<&'a str> {
    let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id && turn.status == TurnStatus::Error)?;
    turn.error.as_deref()
}

/// The attempts from one item to another, with what each was told.
pub(super) fn attempts<'a>(open: &'a Conversation, items: Range<usize>) -> Vec<(&'a Message, String)> {
    let assistant = open.messages[items].iter().filter(|message| message.head.role == Role::Assistant);
    let told = |message: &'a Message| {
        let errors = message.parts.iter().filter_map(|part| match part {
            Part::Error { message } => Some(&**message),
            _ => None,
        });
        let told = errors.collect::<Vec<_>>().join("\n");
        (message, if told.is_empty() { cause(open, message).unwrap_or_default().into() } else { told })
    };
    assistant.map(told).collect()
}

/// A time that the agent woke and had nothing for the person: its messages, and what makes it the same as another.
struct Wake<'a> {
    items: Range<usize>,
    key: (Operation, Option<&'a str>, &'a str),
}

fn quiet(open: &Conversation) -> Vec<Wake<'_>> {
    if !open.turns.iter().any(|turn| turn.quiet == Some(true)) {
        return Vec::new();
    }
    let turns: HashMap<_, _> = open.turns.iter().map(|turn| (turn.id, turn)).collect();
    let (mut wakes, mut start) = (Vec::new(), 0);
    for said in open.messages.chunk_by(|one, next| one.head.turn_id == next.head.turn_id) {
        let items = start..start + said.len();
        start = items.end;
        let wake =
            turns.get(&said[0].head.turn_id).and_then(|turn| Some((turn.execution.operation?, reason(turn, said)?)));
        if let Some((operation, reason)) = wake {
            let opening = said.iter().find(|message| message.head.role != Role::Assistant);
            wakes.push(Wake { items, key: (operation, opening.and_then(super::marker::label), reason) });
        }
    }
    wakes
}

/// What it looked at, when that is all there is to say: nothing failed, nothing was found and nothing else was said.
fn reason<'a>(turn: &Turn, said: &'a [Message]) -> Option<&'a str> {
    let wakes = matches!(turn.execution.operation, Some(Operation::Routine | Operation::Event));
    if !wakes || turn.quiet != Some(true) || turn.status != TurnStatus::Done {
        return None;
    }
    let mut answer = None;
    for message in said {
        if message.head.state == MessageState::Error {
            return None;
        }
        for part in &message.parts {
            match part {
                Part::Text(text) if text.more.contains_key("backgroundLost") => return None,
                Part::Text(text) if message.head.role == Role::Assistant && !text.text.trim().is_empty() => {
                    if answer.replace(text.text.trim()).is_some() {
                        return None;
                    }
                }
                Part::Tool(call) => {
                    let done = call.status == ToolStatus::Done && call.exit_code.unwrap_or_default() == 0;
                    if !done || call.user_run.is_some() {
                        return None;
                    }
                }
                Part::Text(_) | Part::Thinking(_) | Part::Compaction { .. } => {}
                _ => return None,
            }
        }
    }
    let answer = answer?;
    let marked = answer.get(..QUIET.len()).filter(|mark| mark.eq_ignore_ascii_case(QUIET))?;
    let reason = answer[marked.len()..].strip_prefix([' ', '\t'])?.trim();
    let small = reason.to_ascii_lowercase();
    let single = !reason.is_empty() && !reason.contains('\n') && !small.contains(QUIET) && !small.contains("[spotted]");
    single.then_some(reason)
}

/// What an agent begins with when there is nothing to read.
const QUIET: &str = "[quiet]";

/// The lines that stand for the times the agent woke for nothing: one for a series, and one of its own.
pub(super) fn lines(scene: &Scene, item: usize, series: Option<(usize, usize)>, own: bool, opens: bool) -> Sheet {
    let Scene { set, open, width, .. } = *scene;
    let message = &open.messages[item];
    let turn = message.head.turn_id;
    let said = &open.messages[item..];
    let said = &said[..said.iter().take_while(|other| other.head.turn_id == turn).count()];
    let why = open.turns.iter().find(|known| known.id == turn).and_then(|turn| reason(turn, said)).unwrap_or_default();
    let mut sheet = Sheet::default();
    if let Some((count, last)) = series {
        let name = set.words.fill(CHECKED_TIMES, count).replace("{why}", why);
        let at = open.messages[last].head.created_at;
        let row = row(set, &name, None, set.words.clock(at), (own, Fold::Series(turn)), width);
        sheet.place(&row, Vec2::ZERO);
    }
    if own {
        let mut name = set.words.fill(CHECKED, why);
        let did = said.iter().filter_map(|message| runs::did(set.words, message));
        did.for_each(|did| name.extend([" · ", &did]));
        let time = set.words.clock(message.head.created_at);
        let top = if sheet.size.y > 0.0 { sheet.size.y + super::GAP } else { 0.0 };
        let made = said.iter().flat_map(|message| &message.parts).find_map(|part| summary(set, part));
        sheet.place(&row(set, &name, made, time, (opens, Fold::Quiet(turn)), width), vec2(0.0, top));
    }
    sheet.size.x = width;
    sheet
}

/// What a summary of the older messages made of them.
fn summary(set: &Setter, part: &Part) -> Option<String> {
    let Part::Compaction { pre_tokens, post_tokens, .. } = part else { return None };
    let (Some(pre), Some(post)) = (*pre_tokens, *post_tokens) else {
        return Some(set.words.say(SUMMARIZED).into());
    };
    Some(set.words.fill(SUMMARIZED_TO, set.words.short(pre)).replace("{to}", &set.words.short(post)))
}

fn row(set: &Setter, name: &str, made: Option<String>, time: String, opens: (bool, Fold), width: f32) -> Sheet {
    let mut line = super::line::Line::new(set);
    line.icon(0.0, icon::CIRCLE_CHECK, set.theme.subtle);
    line.clip(6.0, name, set.theme.muted, width - if made.is_some() { 400.0 } else { 200.0 });
    if let Some(made) = &made {
        line.icon(8.0, icon::FOLD, set.theme.subtle);
        line.words(4.0, made, set.theme.muted);
    }
    line.words(8.0, &time, set.theme.subtle);
    let name = made.map_or_else(|| name.into(), |made| format!("{name} · {made}"));
    line.ruled(width, &name, Some(opens))
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{AccountId, MessageId, ThreadId, TurnId};
    use serde_json::{Value, json};

    /// What a turn is for, how it ended, and who said what in it.
    type Told<'a> = (Value, &'a str, &'a [(&'a str, Value)]);

    fn open(turns: &[Told]) -> Conversation {
        let thread = ThreadId::new();
        let (mut messages, mut rows) = (Vec::new(), Vec::new());
        for (operation, status, said) in turns {
            let turn = TurnId::new();
            let execution = json!({
                "providerId": "echo", "accountId": AccountId::new(), "model": null, "effort": null, "speed": null,
                "permissionMode": "default", "sessionId": null, "sessionGeneration": 0, "selectionVersion": 0,
                "operation": operation,
            });
            let row = json!({
                "id": turn, "threadId": thread, "status": status, "queuedAt": 0, "startedAt": 0, "finishedAt": 1,
                "usage": null, "error": null, "execution": execution, "quiet": true,
            });
            rows.push(serde_json::from_value(row).unwrap());
            for (role, part) in *said {
                let message = json!({
                    "id": MessageId::new(), "threadId": thread, "turnId": turn, "role": role, "state": "complete",
                    "createdAt": 0, "parts": [part],
                });
                messages.push(serde_json::from_value::<api::messages::Message>(message).unwrap().into());
            }
        }
        Conversation::holding(thread, messages, rows)
    }

    fn text(said: &str) -> Value {
        json!({ "type": "text", "text": said })
    }

    #[test]
    fn attempts_that_fail_in_a_row_are_one_card() {
        let error = |why: &str| ("assistant", json!({ "type": "error", "message": why }));
        let failed = |why: &str| [("system", text("Go on")), error(why)];
        let (one, two) = (failed("Down"), failed("Still down"));
        let done = [("system", text("Go on")), ("assistant", text("Done"))];
        let turns = [
            (json!("resume"), "error", &one[..]),
            (json!("resume"), "error", &two[..]),
            (json!("resume"), "done", &done[..]),
            (json!("resume"), "error", &one[..]),
        ];
        let open = open(&turns);
        let shapes = shapes(&open, &HashSet::new());
        assert_eq!(shapes[..4], [Shape::Gone, Shape::Gone, Shape::Gone, Shape::Failed(0)]);
        assert_eq!(shapes[4..], [Shape::Whole; 4], "one alone stays as it is");
        let told: Vec<_> = attempts(&open, 0..4).into_iter().map(|(_, why)| why).collect();
        assert_eq!(told, ["Down", "Still down"]);
    }

    #[test]
    fn an_agent_that_wakes_for_nothing_leaves_a_line() {
        let wake = |said: &str| [("system", text("Routine")), ("assistant", text(said))];
        let (same, other) = (wake("[quiet] no news"), wake("[quiet] all is calm"));
        let (two, found) = (wake("[quiet] one\ntwo"), wake("Eleven bikes came back"));
        let turns = [&same, &same, &other, &two, &found].map(|said| (json!("routine"), "done", &said[..]));
        let open = open(&turns);
        let folded = shapes(&open, &HashSet::new());
        let line = |series, own, open| Shape::Quiet { series, own, open };
        let quiet = [line(Some((2, 2)), false, false), Shape::Gone, Shape::Gone, Shape::Gone];
        assert_eq!(folded[..4], quiet);
        assert_eq!(folded[4..6], [line(None, true, false), Shape::Gone]);
        assert_eq!(folded[6..], [Shape::Whole; 4], "what says more than a line is read");

        // What is searched for in the second one shows once both are open.
        let folds = over(&open, 3).into_iter().collect();
        let shown = shapes(&open, &folds);
        assert_eq!(shown[..2], [line(Some((2, 2)), true, false), Shape::Gone]);
        assert_eq!(shown[2..4], [line(None, true, true), Shape::Whole]);
        assert!(over(&open, 9).is_empty());
    }
}
