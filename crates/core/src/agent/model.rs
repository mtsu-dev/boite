//! An agent changes what a conversation runs on: its own, that of a subagent, or another it may write to. Here is what
//! it may ask for, and [`change`](super::change) does it.
//!
//! A model of another agent runs on another account, so in a new session that is told the conversation.

use super::change::{BEYOND, change, is_beyond};
use crate::{
    error::{Result, refuse},
    mochis,
    providers::models,
    router::Ctx,
    store::View,
};
use api::{
    AccountId,
    accounts::{Account, AccountStatus},
    agent::{Applies, ModelSet, Pick, SetModelParams},
    providers::{Model, tier},
    threads::Thread,
};

const UNLISTED: &str = "model: name an exact provider/model listed for a connected account (boite delegate models)";

pub async fn set(ctx: Ctx, asked: SetModelParams) -> Result<ModelSet> {
    let SetModelParams { thread_id: source, target, model, account, effort, now } = asked;
    let (app, target, now) = (ctx.app, target.unwrap_or(source), now == Some(true));
    let thread = app.read(|view| {
        let thread = view.get::<Thread>(target)?;
        if is_beyond(view, source, &thread)? { refuse!("{BEYOND}") } else { Ok(thread) }
    })?;
    if model.is_none() && account.is_some() {
        refuse!("account: name the provider/model to run on that account");
    }
    let account = app.read(|view| place(view, &thread, model.as_deref(), account))?;
    if model.is_none() && effort.is_none() {
        if now {
            refuse!("now: name the model or effort to switch to");
        }
        return Ok(said(&thread, &account, picked(&thread), Applies::Current));
    }
    let provider = app.providers.get(&account.provider_id)?;
    let mut listed = match app.read(|view| models::offered(view, &provider, account.id))? {
        Some(listed) => listed,
        None => {
            models::read(app, account.clone(), false).await?;
            app.read(|view| models::known(view, &provider, account.id))?
        }
    };
    if let (Some(own), Some(_), true) = (&thread.model, &effort, account.id == thread.account_id)
        && models::hold(app, &account, own).await?.is_some()
    {
        listed = app.read(|view| models::known(view, &provider, account.id))?;
    }
    let pick = pick(&thread, &account, &listed, model.as_deref(), effort)?;
    app.write_for(ctx.caller, Some(ctx.client), |tx| change(tx, source, target, &account, pick, now))
}

/// The account a model runs on: that of the conversation for a model of its agent. For one of another agent, the
/// account that is named, or the only one that can: nobody guesses who pays.
fn place(view: &View, thread: &Thread, model: Option<&str>, named: Option<AccountId>) -> Result<Account> {
    let (provider, model) = model.and_then(|model| model.split_once('/')).unwrap_or((&thread.provider_id, ""));
    if provider == thread.provider_id {
        if named.is_some_and(|named| named != thread.account_id) {
            let own = thread.account_id;
            refuse!("account: models of {provider} stay on this thread's account {own}; omit account");
        }
        return view.get(thread.account_id);
    }
    if !view.app.providers.available().iter().any(|known| known.id == provider) {
        refuse!("{UNLISTED}");
    }
    let mut usable = vec![];
    for account in view.rows::<Account>("WHERE provider = ?1 ORDER BY rowid", [provider])? {
        if is_connected(&account) && mochis::may_run(view, thread.id, &account, Some(model.into()))? {
            usable.push(account);
        }
    }
    let ids = || usable.iter().map(|account| account.id.to_string()).collect::<Vec<_>>().join(", ");
    match (named, &usable[..]) {
        (Some(named), _) => match usable.iter().find(|account| account.id == named) {
            Some(account) => Ok(account.clone()),
            None => refuse!(
                "account: expected a connected {provider} account this thread may use: {}",
                if usable.is_empty() { "none".into() } else { ids() }
            ),
        },
        (None, [only]) => Ok(only.clone()),
        (None, []) => refuse!("account: {provider} has no connected account this thread may use"),
        (None, several) => refuse!(
            "account: {provider} has {} connected accounts this thread may use; name one: {}",
            several.len(),
            ids()
        ),
    }
}

pub fn is_connected(account: &Account) -> bool {
    !matches!(account.status, AccountStatus::Unauthenticated | AccountStatus::Error)
}

pub fn picked(thread: &Thread) -> Pick {
    Pick { model: thread.model.clone(), effort: thread.effort.clone(), speed: thread.speed.clone() }
}

pub fn said(thread: &Thread, account: &Account, pick: Pick, when: Applies) -> ModelSet {
    let provider_id = account.provider_id.clone();
    ModelSet {
        thread_id: thread.id,
        provider_id,
        account_id: account.id,
        pick,
        when,
        running: None,
        asked: None,
        stopping: None,
    }
}

/// What a conversation would run on, of what its account lists.
fn pick(
    thread: &Thread,
    account: &Account,
    listed: &[Model],
    model: Option<&str>,
    effort: Option<String>,
) -> Result<Pick> {
    let is_it = |known: &&Model| match model {
        Some(asked) => asked.split_once('/') == Some((&*account.provider_id, &*known.id)),
        None => thread.model.as_ref().map_or(known.default, |own| *own == known.id),
    };
    let is_own = |model: &Model| account.id == thread.account_id && thread.model.as_ref() == Some(&model.id);
    // An older model is only for the conversation that is on it.
    let Some(model) = listed.iter().find(is_it).filter(|model| !model.legacy || is_own(model)) else {
        refuse!("{UNLISTED}");
    };
    let same = is_own(model);
    let effort = effort.or_else(|| thread.effort.clone().filter(|_| same));
    let levels = model.effort.iter().flat_map(|effort| &effort.levels);
    if effort.is_some() && !levels.into_iter().any(|level| Some(&level.id) == effort.as_ref()) {
        refuse!("effort: expected a level listed for this model");
    }
    let speed = thread.speed.as_deref().and_then(|speed| tier(&model.speeds, speed)).map(|tier| tier.id.clone());
    Ok(Pick { model: Some(model.id.clone()), effort, speed })
}
