//! Whether something can be said in a conversation.

use crate::{
    contacts,
    error::{Error, Result, refuse},
    mochis, moves,
    providers::models,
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

/// Refuses a turn that could not run.
pub fn check(db: &Tx, thread: &Thread, seen: Option<u64>) -> Result<()> {
    // One that left is archived too, and nobody writes in it here if it is brought back.
    moves::refuse_locked(thread)?;
    if thread.archived {
        refuse!({ "field": "archived", "expected": false }, "This conversation is archived. Bring it back to write in it.");
    }
    if thread.council_id.is_some() {
        refuse!({ "threadId": thread.id }, "a council's salon runs no agent; post to it through council.post");
    }
    mochis::check_route(db, thread)?;
    if seen.is_some_and(|seen| seen != thread.selection_version) {
        refuse!("The account or the model of this conversation has just changed. Check them, then send it again.");
    }
    threads::refuse_accountless(db, thread)?;
    contacts::refuse_turn(db, thread)?;
    contacts::refuse_work(db, thread.id)?;
    db.app.providers.get(&thread.provider_id)?.runnable().map(drop)
}

/// Why a prompt that waits could not be said, if it could not.
pub fn refusal(db: &Tx, thread: ThreadId, choice: Option<&Choice>, files: &[Attachment]) -> Result<Option<String>> {
    let mut thread = db.get::<Thread>(thread)?;
    if let Some(choice) = choice.filter(|choice| choice.account_id == thread.account_id) {
        thread.model.clone_from(&choice.model);
    }
    match check(db, &thread, None).and_then(|()| check_images(db, &thread, files)) {
        Ok(()) => Ok(None),
        Err(Error::Internal(error)) => Err(Error::Internal(error)),
        Err(error) => Ok(Some(error.problem().message)),
    }
}

pub fn check_images(db: &Tx, thread: &Thread, sent: &[Attachment]) -> Result<()> {
    if sent.iter().any(|attachment| attachment.kind == Kind::Image)
        && let provider = db.app.providers.get(&thread.provider_id)?
        && let account = db.get(thread.account_id)?
        && let Some(blind) = models::blind(db, &provider, &account, (thread.model.as_deref(), &thread.cwd))?
    {
        refuse!("{blind} takes no images: send the prompt without them");
    }
    Ok(())
}

/// Whether the agent of a turn can be given images.
pub fn sees(db: &Tx, Turn { thread_id, execution: on, .. }: &Turn) -> Result<bool> {
    let (provider, account) = (db.app.providers.get(&on.provider_id)?, db.get(on.account_id)?);
    let cwd = db.get::<Thread>(*thread_id)?.cwd;
    Ok(models::blind(db, &provider, &account, (on.model.as_deref(), &cwd))?.is_none())
}
