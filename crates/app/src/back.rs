//! Going back on what was said: a prompt taken back to be written again, or to be sent again as it was.

use crate::{
    link::Link,
    store::{Conversation, News},
};
use api::{
    MessageId, ThreadId,
    branches::{PointParams, Rewind, RewindParams, Unrewind},
    composer::Queued,
    messages::{Attachment, Kind},
    turns::{Start, StartParams},
};

/// Takes a prompt and what followed it out of the conversation. It goes back in the box, or is sent again.
pub fn take(link: &Link, thread_id: ThreadId, message_id: MessageId, edit: bool) {
    let params = RewindParams { point: PointParams { thread_id, message_id }, keep: true, images: false };
    link.try_ask::<Rewind>(params, move |answer| {
        let taken = answer.map_err(|problem| problem.message);
        let read = taken.and_then(|taken| Ok((taken.thread.read().map_err(|error| error.to_string())?, taken)));
        match read {
            Ok((thread, taken)) => {
                let mut open = Box::new(Conversation::from(thread));
                open.taken = Some(message_id);
                let news = if edit { News::TakenBack } else { News::Again };
                news(open, taken.prompt, taken.attachments)
            }
            Err(reason) => News::Refused(reason),
        }
    });
}

/// Takes a prompt out for this one, which goes in its place once that is done.
pub fn replace(link: &Link, thread_id: ThreadId, message_id: MessageId, prompt: Queued) {
    let images = prompt.attachments.iter().any(|file| file.kind == Kind::Image);
    let params = RewindParams { point: PointParams { thread_id, message_id }, keep: true, images };
    link.try_ask::<Rewind>(params, move |answer| {
        let taken = answer.map_err(|problem| problem.message);
        let read = taken.and_then(|taken| taken.thread.read().map_err(|error| error.to_string()));
        News::Replaced(thread_id, message_id, prompt.into(), read.map(|thread| Box::new(Conversation::from(thread))))
    });
}

/// Gives back what was taken.
pub fn give(link: &Link, thread_id: ThreadId, message_id: MessageId) {
    link.try_ask::<Unrewind>(PointParams { thread_id, message_id }, |answer| {
        News::read(answer.map(|back| back.thread), |back| News::Opened(Box::new(Conversation::from(back))))
    });
}

/// Sends a prompt that was taken back, with the files that went with it.
pub fn again(link: &Link, thread_id: ThreadId, prompt: String, attachments: Vec<Attachment>) {
    let params = StartParams {
        thread_id,
        prompt: prompt.clone(),
        attachments: attachments.clone(),
        attachment_ids: Vec::new(),
        preview_references: Vec::new(),
        expected_selection_version: None,
        client_request_id: None,
    };
    link.try_ask::<Start>(params, move |answer| match answer {
        Ok(turn) => News::Turn(turn.into()),
        Err(problem) => News::NotSentAgain(thread_id, prompt, attachments, problem.message),
    });
}
