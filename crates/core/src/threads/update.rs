//! What a person changes of a conversation: its title, and what runs it.

use super::{Slash, row, selection};
use crate::{
    App, agent,
    asks::always,
    context,
    error::{Result, refuse},
    moves,
    providers::{Provider, models},
    store::{Db, Document, Tx},
    turns, words,
};
use api::{
    Json,
    accounts::Account,
    agent::Pick,
    threads::{AfterSwitch, CommandsChanged, Switch, SwitchParams, Thread, TitleSource, TitleState, UpdateParams},
};
use tokio::runtime::Handle;

/// Has the agent list its models when one is chosen that nobody could check. It holds the client that chooses, as its
/// picker would, and so its changes stay in their order.
pub(super) fn learn(app: &'static App, asked: &mut UpdateParams) -> Result<()> {
    let (effort, speed) = (asked.effort.clone().flatten(), asked.speed.clone().flatten());
    if asked.model.is_none() && effort.is_none() && speed.is_none() {
        return Ok(());
    }
    let own = app.read(|view| view.get::<Thread>(asked.thread_id))?;
    let account = asked.account_id.unwrap_or(own.account_id);
    let model = asked.model.clone().unwrap_or_else(|| own.model.filter(|_| account == own.account_id));
    Handle::current().block_on(selection::learn(app, account, &Pick { model, effort, speed }))
}

pub fn update(tx: &mut Tx, asked: UpdateParams) -> Result<Json<Thread>> {
    let before = tx.get::<Thread>(asked.thread_id)?;
    moves::refuse_locked(&before)?;
    if asked.expected_selection_version.is_some_and(|seen| seen != before.selection_version) {
        refuse!(
            { "says": "choice-changed", "threadId": before.id },
            "The account or the model of this conversation has just changed. Check them, then choose again."
        );
    }
    let mut thread = before.clone();
    if let Some(title) = asked.title.as_ref().filter(|title| !words::is_blank(title)) {
        thread.title.clone_from(title);
        thread.title_source = TitleSource::User;
        let version = thread.title_state.map_or(0, |state| state.version) + 1;
        thread.title_state = Some(TitleState { version, needs_refinement: false });
    }
    thread.permission_mode = asked.permission_mode.unwrap_or(thread.permission_mode);
    choose(tx, &mut thread, &asked)?;
    let choices =
        |of: &Thread| (of.account_id, of.model.clone(), of.effort.clone(), of.speed.clone(), of.permission_mode);
    let has_moved = choices(&thread) != choices(&before);
    if has_moved {
        thread.selection_version += 1;
    }
    if thread.permission_mode != before.permission_mode {
        always::forget(tx, thread.id)?;
    }
    tx.put(&thread)?;
    if (thread.account_id, &thread.model) != (before.account_id, &before.model) {
        turns::moved(tx, &thread)?;
    }
    if has_moved {
        turns::chosen(tx, &before, &thread)?;
        agent::outdated(tx, thread.id)?;
    }
    let thread = tx.get::<Thread>(thread.id)?;
    row(tx, &thread)
}

/// Makes the account, the model, the level and the speed that a person chose those of the conversation.
fn choose(tx: &mut Tx, thread: &mut Thread, asked: &UpdateParams) -> Result<()> {
    let picks = asked.model.is_some() || asked.effort.is_some() || asked.speed.is_some();
    let account = match asked.account_id {
        Some(account) => tx.get::<Account>(account)?,
        None => match tx.find::<Account>(thread.account_id)? {
            Some(account) => account,
            None if picks => return refuse_accountless(tx, thread),
            None => return Ok(()),
        },
    };
    let is_other = account.id != thread.account_id;
    if !picks && !is_other {
        return Ok(());
    }
    let provider = tx.app.providers.get(&account.provider_id)?;
    if is_other {
        go_to(tx, thread, &account, &provider, asked.require_saved_session)?;
    }
    let held = thread.clone();
    let model = asked.model.clone().unwrap_or_else(|| thread.model.clone());
    // Another model starts at its own level, and at the usual speed.
    let same = model == thread.model && !is_other;
    let own = |field: &Option<String>| field.clone().filter(|_| same);
    let pick = Pick {
        effort: asked.effort.clone().unwrap_or_else(|| own(&thread.effort)),
        speed: asked.speed.clone().unwrap_or_else(|| own(&thread.speed)),
        model,
    };
    let is_new = !same || pick.effort != thread.effort || pick.speed != thread.speed;
    let pick = if is_new { selection::check(tx, &provider, account.id, pick, Some(&held))? } else { pick };
    if pick.model != thread.model
        && let Some(context) = &mut thread.context
    {
        // The window it was read in is that of the other model.
        context.window = None;
    }
    (thread.model, thread.effort, thread.speed) = (pick.model, pick.effort, pick.speed);
    Ok(())
}

/// Leaves the session of the conversation for one on another account.
fn go_to(tx: &mut Tx, thread: &mut Thread, account: &Account, provider: &Provider, wants_saved: bool) -> Result<()> {
    if wants_saved && !turns::can_come_back(tx, thread, account)? {
        refuse!(
            { "says": "session-gone", "field": "accountId", "expected": "an account with a resumable session" },
            "the saved session can no longer resume; review the account switch again"
        );
    }
    provider.runnable()?;
    if account.provider_id != thread.provider_id {
        let from = tx.app.providers.get(&thread.provider_id);
        let from = from.map_or_else(|_| thread.provider_id.clone(), |known| known.name.clone());
        thread.context_mode = context::on(provider, thread.context_mode.take(), &from)?;
    }
    let is_other = account.provider_id != thread.provider_id;
    let model = if is_other { models::start(tx, provider, account.id)? } else { thread.model.clone() };
    hand_over(tx, thread, account, model)
}

/// Another account goes on with the conversation, on that model.
pub fn hand_over(tx: &mut Tx, thread: &mut Thread, account: &Account, model: Option<String>) -> Result<()> {
    let go_on = turns::moves(tx, thread, account)?;
    // The next agent says which ones it has.
    Slash::default().put(tx, thread.id)?;
    tx.emit(&CommandsChanged { thread_id: thread.id, commands: vec![] });
    turns::review(tx, thread.id);
    (thread.account_id, thread.provider_id, thread.model) = (account.id, account.provider_id.clone(), model);
    go_on(thread);
    Ok(())
}

/// Nothing runs in a conversation whose account was removed, until a person chooses another in it.
pub fn refuse_accountless(db: &Db, thread: &Thread) -> Result<()> {
    if db.find::<Account>(thread.account_id)?.is_some() {
        return Ok(());
    }
    refuse!(
        {
            "says": "account-gone",
            "threadId": thread.id,
            "accountId": thread.account_id,
            "field": "accountId",
            "expected": "an existing account"
        },
        "accountId: The account of this conversation was removed. Choose another one in it first."
    )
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
