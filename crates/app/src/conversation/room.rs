//! The room that a conversation keeps under its last prompt, for the answer to fill it and not to push the prompt up.

use super::{BOTTOM, Place, Shown, Timeline};
use crate::{
    said::TOP,
    store::{Conversation, Store},
};
use api::{
    MessageId,
    messages::{Part, Role},
    turns::TurnStatus,
};

/// What an answer takes under its prompt with its first line: who says it, that line, its dots, and the line of its turn.
const ANSWER: f32 = 153.0;

#[derive(Default)]
pub(super) struct Room {
    kept: Option<Kept>,
    /// The last message there was in the frame before.
    last: Option<MessageId>,
    pub tall: f32,
}

impl Room {
    /// The core may have the prompt before a frame shows it on its way: it is known by what it comes after.
    pub(super) fn sends(&mut self, open: Option<&Conversation>) {
        self.kept = open.map(|open| Kept::Going { after: open.messages.last().map(|last| last.head.id), shows: false });
    }

    /// The core refused what was on its way. Who scrolled away from it stays there.
    pub(super) fn returns(&mut self) {
        if matches!(self.kept, Some(Kept::Going { .. })) {
            self.kept = (self.tall > 0.0).then_some(Kept::Left);
        }
    }

    /// What was on its way is over the box: it waits there, or its core is away.
    pub(super) fn waits(&mut self) {
        if let Some(Kept::Going { shows, .. }) = &mut self.kept {
            *shows = false;
        }
    }

    /// The person goes to the end of what is there.
    pub(super) fn ends(&mut self) {
        self.kept = None;
    }
}

#[derive(Clone, Copy)]
enum Kept {
    /// For what just left the box, and comes after that message. One that is sent again `shows` nowhere on its way.
    Going { after: Option<MessageId>, shows: bool },
    /// For a prompt that was sent from here: it stands at the top of the view until its agent works.
    Sent(MessageId),
    /// For one that began by itself, from the queue or another device: only what its answer begins in, until that is
    /// over. The person may still be at the answer before it.
    Began(MessageId),
    /// For who scrolled away from a prompt that has it no more: what is in view stays there, until they are at the end.
    Left,
}

/// Whether the last message is a prompt that begins a turn, and nothing has answered it.
fn begins(open: &Conversation) -> bool {
    let [.., before, last] = &open.messages[..] else { return false };
    last.head.role == Role::User && before.head.turn_id != last.head.turn_id
}

/// Whether an answer still has the room under this prompt to itself: until it is over, or the person writes more. It
/// gives back all of the view once its agent `works`.
fn holds(open: &Conversation, prompt: MessageId, works: bool) -> bool {
    let Some(item) = open.item(prompt) else { return false };
    let id = open.messages[item].head.turn_id;
    let turn = open.turns.iter().find(|turn| turn.id == id);
    let does = |part: &Part| matches!(part, Part::Thinking(_) | Part::Tool(_));
    turn.is_none_or(|turn| matches!(turn.status, TurnStatus::Queued | TurnStatus::Running))
        && open.messages[item + 1..].iter().all(|message| {
            message.head.role != Role::User && message.head.turn_id == id && !(works && message.parts.iter().any(does))
        })
}

impl Timeline {
    /// Whose room is kept from here on.
    pub(super) fn reserve(&mut self, store: &Store, open: &Conversation) {
        let (last, is_at_end) = (open.messages.last().map(|last| last.head.id), self.place == Place::End);
        let room = &mut self.room;
        if room.kept.is_none() && room.last.is_some() && last != room.last && is_at_end && begins(open) {
            room.kept = last.map(Kept::Began);
        }
        room.last = last;
        if let Some(Kept::Going { after, shows }) = &mut room.kept {
            *shows |= !store.going.is_empty();
            let after = *after;
            let from = after.map_or(Some(0), |after| open.item(after).map(|item| item + 1));
            let since = from.map_or(&[][..], |from| &open.messages[from..]);
            // Where something else came after all, there is nothing to raise.
            if store.going.is_empty() && (from.is_none() || !since.is_empty()) {
                let prompt = since.iter().rfind(|message| message.head.role == Role::User);
                room.kept = prompt.map(|prompt| Kept::Sent(prompt.head.id));
            }
        }
        // The cards of what waits for the person take their own room. Those of its agents may wait for long.
        let asks = open.waits()
            || store.requests.iter().any(|asked| asked.thread() == open.thread)
            || store.secrets.iter().any(|asked| asked.thread_id == open.thread);
        let is_kept = |kept: Kept| match kept {
            Kept::Left => !is_at_end,
            _ if asks => false,
            Kept::Going { .. } => true,
            Kept::Sent(prompt) => holds(open, prompt, true),
            Kept::Began(prompt) => holds(open, prompt, false),
        };
        room.kept = room.kept.and_then(|kept| {
            if is_kept(kept) { Some(kept) } else { (!is_at_end && room.tall > 0.0).then_some(Kept::Left) }
        });
    }

    /// Makes that room under all that was said, as large as what is under the prompt leaves it.
    pub(super) fn make_room(&mut self, shown: &Shown, view: f32) {
        let had = std::mem::take(&mut self.room.tall) > 0.0;
        let open = shown.scene.open;
        let end = open.messages.len();
        let (item, is_whole) = match self.room.kept {
            None => return,
            Some(Kept::Going { shows: false, .. }) if !had => return,
            Some(Kept::Left | Kept::Going { shows: false, .. }) => return self.keep_place(shown, view),
            Some(Kept::Going { .. }) => (Some(end), true),
            Some(Kept::Sent(prompt)) => (open.item(prompt), true),
            Some(Kept::Began(prompt)) => (open.item(prompt), false),
        };
        let Some(item) = item else { return };
        let mut tall = self.height(shown, item);
        let laid = open.messages.get(item).and_then(|prompt| self.laid.get(&prompt.head.id));
        // What stands over the prompt goes out of view with the rest.
        let over = laid.map_or(self.end.said + shown.over, |laid| laid.tops.said + laid.parts.over);
        tall -= over;
        let mut whole = view - TOP;
        if !is_whole {
            whole = whole.min(tall + ANSWER + BOTTOM);
        }
        for item in item + 1..=end {
            if tall >= whole {
                return;
            }
            tall += self.height(shown, item);
        }
        self.room.tall = (whole - tall).max(0.0);
    }

    /// No more of it than what is in view needs to stay there. With that much the end is just out of view: at the end, the
    /// answer would take the view along.
    fn keep_place(&mut self, shown: &Shown, view: f32) {
        let Place::At(item, mut bottom) = self.place else { return };
        for item in item..=shown.scene.open.messages.len() {
            if bottom > view {
                return;
            }
            bottom += self.height(shown, item);
        }
        self.room.tall = (view + 1.0 - bottom).max(0.0);
    }
}
