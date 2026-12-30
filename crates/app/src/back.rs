//! Going back on what was said: a prompt taken back to be written again, or to be sent again as it was.

use crate::{
    link::Link,
    store::{Conversation, News},
    toasts::files::Moved,
};
use api::{
    MessageId, Problem, ThreadId,
    branches::{PointParams, Rewind, RewindParams, Rewound, Unrewind},
    composer::Queued,
    messages::{Attachment, Kind},
    turns::{Start, StartParams},
};
use serde_json::Value;

/// A prompt, and what it names of pages of the web.
pub type Prompt = (String, Vec<Value>);

/// The conversation without what was taken out of it, and what became of its files.
fn left(taken: &mut Rewound) -> Result<Box<Conversation>, String> {
    let thread = taken.thread.read().map_err(|error| error.to_string())?;
    let mut open = Box::new(Conversation::from(thread));
    open.moved = taken.files.take().map(Moved::Taken);
    Ok(open)
}

/// Takes a prompt and what followed it out of the conversation. It goes back in the box, or is sent again.
pub fn take(link: &Link, thread_id: ThreadId, message_id: MessageId, edit: bool) {
    let params = RewindParams { point: PointParams { thread_id, message_id }, keep: true, images: false };
    link.try_ask::<Rewind>(params, move |answer| {
        let taken = answer.map_err(|problem| problem.message);
        let read = taken.and_then(|mut taken| Ok((left(&mut taken)?, taken)));
        match read {
            Ok((mut open, taken)) => {
                open.taken = Some(message_id);
                let news = if edit { News::TakenBack } else { News::Again };
                news(open, (taken.prompt, taken.preview_references), taken.attachments)
            }
            Err(reason) => News::Refused(reason),
        }
    });
}

/// The conversation has this prompt no more: another device took it out, or an answer was lost on its way.
fn is_gone(problem: &Problem) -> bool {
    problem.data.as_ref().is_some_and(|data| data["field"] == "messageId" && data.get("says").is_none())
}

/// Takes a prompt out for this one, which goes in its place once that is done.
pub fn replace(link: &Link, thread_id: ThreadId, message_id: MessageId, prompt: Queued) {
    let images = prompt.attachments.iter().any(|file| file.kind == Kind::Image);
    let params = RewindParams { point: PointParams { thread_id, message_id }, keep: true, images };
    link.try_ask::<Rewind>(params, move |answer| {
        let taken = answer.map_err(|problem| (is_gone(&problem), problem.message));
        News::Replaced(
            thread_id,
            message_id,
            prompt.into(),
            taken.and_then(|mut taken| left(&mut taken).map_err(|why| (false, why))),
        )
    });
}

/// Gives back what was taken.
pub fn give(link: &Link, thread_id: ThreadId, message_id: MessageId) {
    link.try_ask::<Unrewind>(PointParams { thread_id, message_id }, |answer| {
        let (thread, files) = answer.map_or_else(|why| (Err(why), None), |back| (Ok(back.thread), Some(back.files)));
        News::read(thread, |back| {
            let mut open = Box::new(Conversation::from(back));
            open.moved = files.map(Moved::Back);
            News::Opened(open)
        })
    });
}

/// Sends a prompt that was taken back, with the files that went with it.
pub fn again(link: &Link, thread_id: ThreadId, prompt: Prompt, attachments: Vec<Attachment>) {
    let params = StartParams {
        thread_id,
        prompt: prompt.0.clone(),
        attachments: attachments.clone(),
        attachment_ids: Vec::new(),
        preview_references: prompt.1.clone(),
        expected_selection_version: None,
        client_request_id: None,
    };
    link.try_ask::<Start>(params, move |answer| match answer {
        Ok(turn) => News::Turn(turn.into()),
        Err(problem) => News::NotSentAgain(thread_id, prompt, attachments, problem.message),
    });
}
