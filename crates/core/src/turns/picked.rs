//! What a prompt that waited was written for: the person may have chosen something else for the conversation since.
//!
//! Only the permissions are those of now. They are about what the person allows, not about what they ask.

use super::left;
use crate::{
    error::{Result, refuse},
    providers::models,
    store::Tx,
};
use api::{accounts::Account, composer::Choice, threads::Thread};

/// Puts `thread` on what a prompt was written for, for the turn that is made of it.
pub fn be_on(tx: &mut Tx, thread: &mut Thread, choice: Choice) -> Result<()> {
    if choice.account_id != thread.account_id {
        let Some(account) = tx.find::<Account>(choice.account_id)? else {
            refuse!(
                { "says": "account-removed" },
                "The account of this message was removed. Choose another one, then write it again."
            );
        };
        (thread.session_generation, thread.session_id) = left::place(tx, thread.id, &account)?;
        (thread.account_id, thread.provider_id) = (account.id, account.provider_id);
    }
    let Choice { model, effort, speed, .. } = choice;
    let speed = speed.flatten();
    if (&model, &effort) != (&thread.model, &thread.effort) {
        models::check(tx, thread, model.as_deref(), effort.as_deref())?;
    }
    (thread.model, thread.effort, thread.speed) = (model, effort, speed);
    Ok(())
}
