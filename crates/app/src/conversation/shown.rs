//! What a frame of the conversation is laid out from, and the turn that a wave or a score stands for.

use crate::{
    said::Scene,
    sheet::Sheet,
    store::{Conversation, Message},
    strip::Turn,
    team::{State, Team},
    work::Course,
};
use api::messages::Role;

/// What a frame shows, and what it is laid out from.
pub(super) struct Shown<'a> {
    pub scene: Scene<'a>,
    /// The team that shows as its score, and not as a card.
    pub score: Option<&'a Team>,
    /// What the agent is at when it does nothing yet.
    pub phase: Option<&'static str>,
    pub tail: Sheet,
    /// How far down it what the person just sent begins.
    pub over: f32,
}

impl<'a> Shown<'a> {
    /// The turn whose wave stands over an item: over the first of its answers, or at the end while it has none.
    pub fn turn(&self, item: usize) -> Option<Turn<'a>> {
        let open = self.scene.open;
        if self.score.is_none() && !self.scene.wave {
            return None;
        }
        let answers = |message: &&Message| message.head.role != Role::User;
        let id = match open.messages.get(item) {
            Some(message) => message.head.turn_id,
            None => open.running()?.id,
        };
        let messages: Vec<_> = open.messages.iter().filter(|message| message.head.turn_id == id).collect();
        if messages.iter().copied().find(answers).map(|first| first.head.id)
            != open.messages.get(item).map(|at| at.head.id)
        {
            return None;
        }
        let course = match open.turns.iter().find(|turn| turn.id == id) {
            Some(turn) => Course::of(turn.status, turn.started_at.unwrap_or(turn.queued_at), turn.finished_at),
            // A turn may be known by its messages alone.
            None => Course::of_messages(&messages)?,
        };
        let last = open.messages.last().is_none_or(|last| last.head.turn_id == id) || course.to.is_none();
        let team = self.score.filter(|team| team.turn == id);
        if team.is_none() && !self.scene.wave {
            return None;
        }
        Some(Turn { id, course, messages, last, waits: open.waits(), phase: self.phase, team })
    }
}

/// Whether a team is worth its score: nothing was asked since, or some of it is not done.
pub(super) fn scored(open: &Conversation, team: &Team) -> bool {
    let last = open.messages.last().is_none_or(|last| last.head.turn_id == team.turn);
    last || team.count(State::Done) < team.members.len()
}
