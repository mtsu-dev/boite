//! Whether something can be said in a conversation.

use super::is_free;
use crate::{
    contacts,
    error::{Error, Result, refuse},
    mochis, moves,
    providers::models::{self, To},
    store::Tx,
    threads,
};
use api::{
    ThreadId,
    composer::Choice,
    messages::{Attachment, Kind},
    threads::Thread,
    turns::Turn,
};
use serde_json::json;

/// Refuses a turn that could not run.
pub fn check(db: &Tx, thread: &Thread, seen: Option<u64>) -> Result<()> {
    // One that left is archived too, and nobody writes in it here if it is brought back.
    moves::refuse_locked(thread)?;
    if thread.archived {
        refuse!(
            { "says": "archived-write", "field": "archived", "expected": false },
            "This conversation is archived. Bring it back to write in it."
        );
    }
    if thread.council_id.is_some() {
        refuse!({ "threadId": thread.id }, "a council's salon runs no agent; post to it through council.post");
    }
    mochis::check_route(db, thread)?;
    if seen.is_some_and(|seen| seen != thread.selection_version) {
        refuse!(
            { "says": "selection-changed" },
            "The account or the model of this conversation has just changed. Check them, then send it again."
        );
    }
    threads::refuse_accountless(db, thread)?;
    contacts::refuse_turn(db, thread)?;
    contacts::refuse_work(db, thread.id)?;
    db.app.providers.get(&thread.provider_id)?.runnable().map(drop)
}

/// Refuses what is to run now while something else does, or waits to. Its row says to the client what that is.
pub fn refuse_second(db: &Tx, thread: &Thread) -> Result<()> {
    if is_free(db, thread.id)? {
        return Ok(());
    }
    let row = threads::row(db, thread)?;
    let data = json!({ "says": "turn-running", "threadId": thread.id, "reason": "turn-in-flight", "thread": row });
    Err(Error::Because("this thread already has an in-flight turn".into(), data))
}

/// Why a prompt that waits could not be said, if it could not.
pub fn refusal(db: &Tx, thread: ThreadId, choice: Option<&Choice>, files: &[Attachment]) -> Result<Option<String>> {
    let mut thread = db.get::<Thread>(thread)?;
    if let Some(Choice { provider_id, account_id, model, .. }) = choice.cloned() {
        (thread.provider_id, thread.account_id, thread.model) = (provider_id, account_id, model);
    }
    match check(db, &thread, None).and_then(|()| check_images(db, &thread, files)) {
        Ok(()) => Ok(None),
        Err(Error::Internal(error)) => Err(Error::Internal(error)),
        Err(error) => Ok(Some(error.problem().message)),
    }
}

pub fn check_images(db: &Tx, thread: &Thread, sent: &[Attachment]) -> Result<()> {
    let has_pictures = sent.iter().any(|attachment| attachment.kind == Kind::Image);
    if has_pictures { models::refuse_pictures(db.app, db, thread) } else { Ok(()) }
}

/// Whether the agent of a turn can be given images.
pub fn sees(db: &Tx, Turn { thread_id, execution: on, .. }: &Turn) -> Result<bool> {
    let (provider, account) = (db.app.providers.get(&on.provider_id)?, db.get(on.account_id)?);
    let thread = db.get::<Thread>(*thread_id)?;
    let to = To { model: on.model.as_deref(), cwd: Some(&thread.cwd), thread: Some(&thread) };
    Ok(models::blind(db.app, db, &provider, &account, &to)?.is_none())
}
