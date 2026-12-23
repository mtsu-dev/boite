//! What a person changes of a conversation: its title, and what runs it.

use super::{refuse_busy, row};
use crate::{
    context,
    error::{Result, refuse},
    moves,
    store::{Db, Tx},
    turns,
};
use api::{
    Json,
    accounts::Account,
    threads::{AfterSwitch, Switch, SwitchParams, Thread, TitleSource, UpdateParams},
};

pub fn update(tx: &mut Tx, asked: UpdateParams) -> Result<Json<Thread>> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    moves::refuse_locked(&thread)?;
    if asked.expected_selection_version.is_some_and(|seen| seen != thread.selection_version) {
        refuse!("The account or the model of this conversation has just changed. Check them, then choose again.");
    }
    let account = asked.account_id.filter(|account| *account != thread.account_id);
    let account = account.map(|account| tx.get::<Account>(account)).transpose()?;
    let mut usual = None;
    if let Some(account) = &account {
        refuse_busy(tx, &thread)?;
        let provider = tx.app.providers.get(&account.provider_id)?;
        if thread.provider_id != provider.id {
            let from = tx
                .app
                .providers
                .get(&thread.provider_id)
                .map_or_else(|_| thread.provider_id.clone(), |known| known.name.clone());
            let fits = context::on(&provider, thread.context_mode.clone(), &from)?;
            tx.edit(thread.id, |thread: &mut Thread| thread.context_mode = fits)?;
        }
        usual = provider.default_model();
        turns::review(tx, thread.id);
    }
    let (seen, before) = (thread.selection_version, thread.permission_mode);
    let thread = tx.edit(thread.id, |thread: &mut Thread| choose(thread, asked, account, usual))?;
    if thread.selection_version != seen {
        turns::moved(tx, &thread)?;
    }
    if thread.permission_mode != before {
        turns::permit(tx, &thread)?;
    }
    turns::review(tx, thread.id);
    let thread = tx.get::<Thread>(thread.id)?;
    row(tx, &thread)
}

/// Makes the choices of a person those of the conversation. They have another number once one of them is what runs it.
/// `usual` is the model of another agent's conversations that name none.
fn choose(thread: &mut Thread, asked: UpdateParams, account: Option<Account>, usual: Option<String>) {
    let selection =
        |thread: &Thread| (thread.account_id, thread.model.clone(), thread.effort.clone(), thread.speed.clone());
    let before = selection(thread);
    if let Some(title) = asked.title {
        thread.title = title;
        thread.title_source = TitleSource::User;
    }
    // Another account does not have what this one said: its first prompt is told.
    if let Some(account) = account {
        if account.provider_id != thread.provider_id {
            (thread.model, thread.effort, thread.speed) = (usual, None, None);
        }
        (thread.account_id, thread.provider_id) = (account.id, account.provider_id);
        turns::forget_session(thread);
    }
    thread.permission_mode = asked.permission_mode.unwrap_or(thread.permission_mode);
    for (given, field) in
        [(asked.model, &mut thread.model), (asked.effort, &mut thread.effort), (asked.speed, &mut thread.speed)]
    {
        if let Some(given) = given {
            *field = given;
        }
    }
    // How much another model holds is for that one to say.
    if before.1 != thread.model
        && let Some(context) = &mut thread.context
    {
        context.window = None;
    }
    if before != selection(thread) {
        thread.selection_version += 1;
    }
}

/// What a conversation keeps of its agent's memory with another account.
pub(super) fn preview(db: &Db, asked: SwitchParams) -> Result<Switch> {
    let thread = db.get::<Thread>(asked.thread_id)?;
    let account = db.get::<Account>(asked.account_id)?;
    let session = if thread.account_id == account.id { AfterSwitch::Unchanged } else { AfterSwitch::Fresh };
    Ok(Switch { session })
}
