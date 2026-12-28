//! The attempts that failed one after the other, and the times a cache was kept warm: one line for those in a row.

use super::{Shape, Shapes};
use crate::{
    store::{Conversation, Message},
    times::local,
};
use api::{
    messages::{Part, Role},
    turns::{Operation, Turn, TurnStatus},
};
use std::{collections::HashSet, ops::Range};

impl Shapes {
    pub(super) fn failures(&mut self, open: &Conversation) {
        let shown: Vec<_> = (0..self.shapes.len()).filter(|item| self.shapes[*item] == Shape::Whole).collect();
        let mut at = 0;
        while at < shown.len() {
            match self.in_a_row(open, &shown[at..]) {
                Some(count) => {
                    let items = &shown[at..at + count];
                    items.iter().for_each(|item| self.shapes[*item] = Shape::Gone);
                    self.shapes[items[count - 1]] = Shape::Failed(items[0]);
                    at += count;
                }
                None => at += 1,
            }
        }
    }

    /// How many of these items are attempts that failed, when there are several: each may come after what woke the agent.
    fn in_a_row(&self, open: &Conversation, items: &[usize]) -> Option<usize> {
        let (mut attempts, mut at) = (0, 0);
        let message = |at: usize| items.get(at).map(|item| &open.messages[*item]);
        while let Some(first) = message(at) {
            let wakes = woke(first);
            let Some(error) = message(at + usize::from(wakes)) else { break };
            let day = |message: &Message| local(message.head.created_at).date_naive();
            // A new day is written over the first message of it.
            let parted = at > 0 && day(first) != day(&open.messages[items[at - 1]]) || day(first) != day(error);
            if !self.failed(open, error) || wakes && first.head.turn_id != error.head.turn_id || parted {
                break;
            }
            at += 1 + usize::from(wakes);
            attempts += 1;
        }
        (attempts > 1).then_some(at)
    }

    /// An attempt of which nothing shows but why it ended: the agent said and did nothing, or its steps are closed. A turn
    /// that keeps the cache warm tries nothing.
    fn failed(&self, open: &Conversation, message: &Message) -> bool {
        let left = self.left(message.head.id);
        let shown = || message.parts.iter().enumerate().filter(|(at, _)| !left.contains(at)).map(|(_, part)| part);
        let told = |part: &Part| matches!(part, Part::Error { .. });
        let empty = |part: &Part| matches!(part, Part::Text(text) if text.text.trim().is_empty());
        message.head.role == Role::Assistant
            && !message.streams()
            && shown().all(|part| told(part) || empty(part))
            && (shown().any(told) || cause(open, message).is_some())
            && !open.turns.iter().any(|turn| turn.id == message.head.turn_id && warms(turn))
    }

    /// The attempts from one item to another, with what each was told.
    pub fn attempts<'a>(&self, open: &'a Conversation, items: Range<usize>) -> Vec<(&'a Message, String)> {
        let all = &open.messages[items];
        // One that shows nothing stands for its turn only when no other does.
        let is_gone = |at: usize, message: &Message| {
            let turn = message.head.turn_id;
            let hides = !message.parts.is_empty() && self.left(message.head.id).len() == message.parts.len();
            hides && all[at + 1..].iter().any(|other| other.head.turn_id == turn && self.failed(open, other))
        };
        let failed =
            all.iter().enumerate().filter(|(at, message)| self.failed(open, message) && !is_gone(*at, message));
        let told = |message: &'a Message| {
            let errors = message.parts.iter().filter_map(|part| match part {
                Part::Error { message } => Some(&**message),
                _ => None,
            });
            let told = errors.collect::<Vec<_>>().join("\n");
            (message, if told.is_empty() { cause(open, message).unwrap_or_default().into() } else { told })
        };
        failed.map(|(_, message)| told(message)).collect()
    }

    /// A turn that only keeps the cache warm is a line, and several in a row are one.
    pub(super) fn warm(&mut self, open: &Conversation) {
        let warms = open.turns.iter().filter(|turn| warms(turn));
        let warms: HashSet<_> = warms.map(|turn| turn.id).collect();
        let (mut times, mut stood, mut turn) = (0, None, None);
        for (at, message) in open.messages.iter().enumerate() {
            let id = message.head.turn_id;
            if !warms.contains(&id) {
                if self.shapes[at] != Shape::Gone {
                    (times, stood) = (0, None);
                }
                continue;
            }
            self.shapes[at] = Shape::Gone;
            if turn.replace(id) != Some(id) {
                times += 1;
                stood.replace(at).into_iter().for_each(|before| self.shapes[before] = Shape::Gone);
                self.shapes[at] = Shape::Warm(times);
            }
        }
    }
}

fn warms(turn: &Turn) -> bool {
    turn.execution.operation == Some(Operation::Keepalive)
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

/// Why the turn of a message failed.
fn cause<'a>(open: &'a Conversation, message: &Message) -> Option<&'a str> {
    let turn = open.turns.iter().find(|turn| turn.id == message.head.turn_id && turn.status == TurnStatus::Error)?;
    turn.error.as_deref()
}
