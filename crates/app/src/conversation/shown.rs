//! What a frame of the conversation is laid out from, and the turn whose wave stands at an item.

use crate::{
    said::{Scene, Stack},
    strip::Turn,
    work::Course,
};
use api::{
    messages::Role,
    turns::{Operation, TurnStatus},
};

/// What a frame shows, and what it is laid out from.
pub(super) struct Shown<'a> {
    pub scene: Scene<'a>,
    /// What the agent is at when it does nothing yet.
    pub phase: Option<&'static str>,
    /// What follows the last message, over the wave of the turn at work and under it.
    pub tail: [Stack; 2],
    /// How far down it what the person just sent begins.
    pub over: f32,
}

impl<'a> Shown<'a> {
    /// Whether anything can show at an item: a line may stand for its message, and for many in a row.
    pub fn has(&self, item: usize) -> bool {
        self.scene.shapes.shows(item) || self.scene.cards.iter().any(|card| card.item == item)
    }

    /// The turn whose wave stands under an item: under the last of its messages, and at the end while it is at work. What
    /// comes meanwhile, also from the person, goes over it.
    pub fn turn(&self, item: usize) -> Option<Turn<'a>> {
        let open = self.scene.open;
        if !self.scene.wave {
            return None;
        }
        let works = open.running().map(|turn| turn.id);
        let id = match open.messages.get(item) {
            Some(message) => {
                let id = message.head.turn_id;
                (works != Some(id) && self.scene.shapes.ends(message)).then_some(id)?
            }
            None => works?,
        };
        let messages: Vec<_> = open.messages.iter().filter(|message| message.head.turn_id == id).collect();
        if works != Some(id) && messages.iter().all(|message| message.head.role == Role::User) {
            return None;
        }
        let (status, course) = match open.turns.iter().find(|turn| turn.id == id) {
            // Those do nothing that a person asked for.
            Some(turn) if matches!(turn.execution.operation, Some(Operation::Compact | Operation::Keepalive)) => {
                return None;
            }
            Some(turn) => {
                let from = turn.started_at.unwrap_or(turn.queued_at);
                (turn.status, Course::of(turn.status, from, turn.finished_at))
            }
            // A turn may be known by its messages alone.
            None => (TurnStatus::Done, Course::of_messages(&messages)?),
        };
        // Neither a summary nor a call that keeps a cache warm is a turn that came after it.
        let last = open.messages.iter().rfind(|message| self.scene.shapes.ends(message));
        let last = last.is_none_or(|last| last.head.turn_id == id) || course.to.is_none();
        Some(Turn { id, status, course, messages, last, waits: open.waits(), phase: self.phase })
    }
}
