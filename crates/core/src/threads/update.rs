//! What a person changes of a conversation: its title, and what runs it.

use super::{Slash, row};
use crate::{
    context,
    error::{Error, Result, refuse},
    moves,
    store::{Db, Document, Tx},
    turns,
};
use api::{
    Json,
    accounts::Account,
    threads::{AfterSwitch, CommandsChanged, Switch, SwitchParams, Thread, TitleSource, UpdateParams},
};
use serde_json::json;

pub fn update(tx: &mut Tx, asked: UpdateParams) -> Result<Json<Thread>> {
    let thread = tx.get::<Thread>(asked.thread_id)?;
    moves::refuse_locked(&thread)?;
    if asked.expected_selection_version.is_some_and(|seen| seen != thread.selection_version) {
        refuse!("The account or the model of this conversation has just changed. Check them, then choose again.");
    }
    let account = asked.account_id.filter(|account| *account != thread.account_id);
    let account = account.map(|account| tx.get::<Account>(account)).transpose()?;
    let (mut usual, mut moves) = (None, None);
    if let Some(account) = &account {
        if asked.require_saved_session && !turns::can_come_back(tx, &thread, account)? {
            let data = json!({ "field": "accountId", "expected": "an account with a resumable session" });
            let why = "the saved session can no longer resume; review the account switch again";
            return Err(Error::Because(why.into(), data));
        }
        let provider = tx.app.providers.get(&account.provider_id)?;
        if let Some(context) = &thread.context_mode {
            context::check(&provider, context)?;
        }
        usual = provider.default_model();
        moves = Some(turns::moves(tx, &thread, account)?);
        // The next agent says which ones it has.
        Slash::default().put(tx, thread.id)?;
        tx.emit(&CommandsChanged { thread_id: thread.id, commands: vec![] });
        turns::review(tx, thread.id);
    }
    let before = thread;
    let thread = tx.edit(before.id, |thread: &mut Thread| {
        choose(thread, asked, account, usual);
        if let Some(moves) = moves {
            moves(thread);
        }
    })?;
    if (thread.account_id, &thread.model) != (before.account_id, &before.model) {
        turns::moved(tx, &thread)?;
    }
    if thread.selection_version != before.selection_version {
        turns::chosen(tx, &before, &thread)?;
    }
    let thread = tx.get::<Thread>(thread.id)?;
    row(tx, &thread)
}

/// Makes the choices of a person those of the conversation. They have another number once one of them is what runs it.
/// `usual` is the model of another agent's conversations that name none.
fn choose(thread: &mut Thread, asked: UpdateParams, account: Option<Account>, usual: Option<String>) {
    let selection = |Thread { account_id, model, effort, speed, permission_mode, .. }: &Thread| {
        (*account_id, model.clone(), effort.clone(), speed.clone(), *permission_mode)
    };
    let before = selection(thread);
    if let Some(title) = asked.title {
        thread.title = title;
        thread.title_source = TitleSource::User;
    }
    if let Some(account) = account {
        if account.provider_id != thread.provider_id {
            (thread.model, thread.effort, thread.speed) = (usual, None, None);
        }
        (thread.account_id, thread.provider_id) = (account.id, account.provider_id);
    }
    thread.permission_mode = asked.permission_mode.unwrap_or(thread.permission_mode);
    for (given, field) in
        [(asked.model, &mut thread.model), (asked.effort, &mut thread.effort), (asked.speed, &mut thread.speed)]
    {
        if let Some(given) = given {
            *field = given;
        }
    }
    if before != selection(thread) {
        thread.selection_version += 1;
    }
}

/// What a conversation keeps of its agent's memory with another account.
pub(super) fn preview(db: &Db, asked: SwitchParams) -> Result<Switch> {
    let thread = db.get::<Thread>(asked.thread_id)?;
    let account = db.get::<Account>(asked.account_id)?;
    let session = match () {
        () if thread.account_id == account.id => AfterSwitch::Unchanged,
        () if turns::can_come_back(db, &thread, &account)? => AfterSwitch::Resume,
        () => AfterSwitch::Fresh,
    };
    Ok(Switch { session })
}
