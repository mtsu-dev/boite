//! Going back on what was said: a prompt taken back to be written or sent again, an answer taken up where it was cut, a
//! conversation that goes two ways.

use crate::{
    link::Link,
    store::{Conversation, News},
};
use api::{
    MessageId, ThreadId, TurnId,
    branches::{Fork, ForkParams, PointParams, Rewind, RewindParams, Unrewind},
    turns::{Resume, ResumeParams},
};

/// Takes a prompt and what followed it out of the conversation. It goes back in the box, or is sent again.
pub fn take(link: &Link, thread_id: ThreadId, message_id: MessageId, edit: bool) {
    let params = RewindParams { point: PointParams { thread_id, message_id }, keep: true };
    link.ask::<Rewind>(params, move |answer| {
        let answer = answer.map_err(|problem| problem.message);
        match answer.and_then(|back| Ok((back.thread.read().map_err(|error| error.to_string())?, back.prompt))) {
            Ok((thread, prompt)) => {
                let open = Box::new(Conversation { taken: Some(message_id), ..Conversation::from(thread) });
                if edit { News::TakenBack(open, prompt) } else { News::Again(open, prompt) }
            }
            Err(reason) => News::Refused(reason),
        }
    });
}

/// Gives back what was taken.
pub fn give(link: &Link, thread_id: ThreadId, message_id: MessageId) {
    link.ask::<Unrewind>(PointParams { thread_id, message_id }, |answer| {
        News::read(answer.map(|back| back.thread), |back| News::Opened(Box::new(Conversation::from(back))))
    });
}

pub fn resume(link: &Link, thread_id: ThreadId, turn_id: TurnId) {
    let params = ResumeParams { thread_id, turn_id, model: None, effort: None, expected_selection_version: None };
    link.ask::<Resume>(params, |answer| News::or_refused(answer, |turn| News::Turn(turn.into())));
}

pub fn fork(link: &Link, thread_id: ThreadId, message_id: MessageId) {
    let params = ForkParams { point: PointParams { thread_id, message_id }, worktree: false };
    link.ask::<Fork>(params, |answer| News::read(answer, |thread| News::Forked(Box::new(thread))));
}
