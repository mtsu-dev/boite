//! What a mochi and its subagents may run on: the models its person lists, on the accounts it is granted.

use super::{Mochi, household, of_thread, pass};
use crate::{
    error::{Result, refuse},
    store::{Db, Tx},
    threads, turns,
};
use api::{
    AccountId, MochiId, ThreadId,
    accounts::Account,
    mochis::{Config, Selection},
    threads::{Thread, UpdateParams},
    turns::Turn,
};

/// Whether one may run on a model: its account is granted, and its settings list it.
pub fn allows(db: &Db, mochi: &Mochi, config: &Config, to: &Selection) -> Result<bool> {
    // A route names no model as an empty one.
    let model = to.model.as_deref().or(config.default_route.model.as_deref()).unwrap_or_default();
    let same = |route: &api::team::Profile| {
        route.provider_id == to.provider_id && route.account_id == to.account_id && route.model == model
    };
    Ok(is_granted(db, mochi.profile.id, to.account_id)? && config.allowed_routes.iter().any(same))
}

pub fn is_granted(db: &Db, mochi: MochiId, account: AccountId) -> Result<bool> {
    Ok(granted(db, mochi)?(account))
}

/// Says of each account whether a mochi may use it. One that nobody spoke of is for all.
pub fn granted(db: &Db, mochi: MochiId) -> Result<impl Fn(AccountId) -> bool + use<>> {
    let grants = household(db)?.grants;
    Ok(move |account| {
        let of_account = grants.iter().find(|grant| grant.account_id == account);
        of_account.and_then(|grant| grant.agent_ids.as_ref()).is_none_or(|ids| ids.contains(&mochi))
    })
}

/// A person picks another model in the conversation of a mochi: only one that its settings list.
pub fn check_pick(tx: &Tx, asked: &UpdateParams) -> Result<()> {
    if asked.account_id.is_none() && asked.model.is_none() {
        return Ok(());
    }
    let thread = tx.get::<Thread>(asked.thread_id)?;
    let account = match asked.account_id {
        Some(account) => tx.get::<Account>(account)?,
        // The change itself says that the account was removed.
        None => match tx.find::<Account>(thread.account_id)? {
            Some(account) => account,
            None => return Ok(()),
        },
    };
    if !may_run(tx, thread.id, &account, asked.model.clone().unwrap_or(thread.model))? {
        let name = of_thread(tx, thread.id)?.map(|mochi| mochi.name().to_string()).unwrap_or_default();
        refuse!("model: {name} runs only on the models its settings allow; change its model in its settings");
    }
    Ok(())
}

/// Whether a conversation may run on a model of an account. Only that of a mochi has limits.
pub fn may_run(db: &Db, thread: ThreadId, account: &Account, model: Option<String>) -> Result<bool> {
    let Some(mochi) = of_thread(db, thread)? else { return Ok(true) };
    let to = Selection {
        provider_id: account.provider_id.clone(),
        account_id: account.id,
        model,
        ..mochi.profile.own.selection.clone()
    };
    allows(db, &mochi, &mochi.config(), &to)
}

/// Whether a conversation may still run on what it is set to: that of a mochi, or of one of its subagents. A pass runs on
/// what either may.
pub fn may_go_on(db: &Db, thread: &Thread) -> Result<bool> {
    let Some(mochi) = of_thread(db, thread.parent_thread_id.unwrap_or(thread.id))? else { return Ok(true) };
    let config = mochi.config();
    let to = Selection {
        provider_id: thread.provider_id.clone(),
        account_id: thread.account_id,
        model: thread.model.clone(),
        ..mochi.profile.own.selection.clone()
    };
    let is_its_own = thread.parent_thread_id.is_none();
    if (is_its_own || pass::runs(db, thread.id)?) && allows(db, &mochi, &config, &to)? {
        return Ok(true);
    }
    Ok(!is_its_own && allows_beside(db, &mochi, &config, &to)?)
}

/// Whether a subagent of one may run on a model: on those that its person lists, else on any unless they said no.
pub fn allows_beside(db: &Db, mochi: &Mochi, config: &Config, to: &Selection) -> Result<bool> {
    let model = to.model.as_deref().or(config.default_route.model.as_deref()).unwrap_or_default();
    let same = |profile: &api::team::Profile| {
        profile.provider_id == to.provider_id && profile.account_id == to.account_id && profile.model == model
    };
    let team = &config.subagents;
    let is_listed = match &team.profiles[..] {
        [] => team.any_model != Some(false),
        listed => listed.iter().any(same),
    };
    Ok(is_listed && is_granted(db, mochi.profile.id, to.account_id)?)
}

/// Refuses the child of a mochi on another machine a model that its person does not list. The accounts are up to the
/// owner of that machine.
pub fn may_run_afar(db: &Db, thread: ThreadId, provider: &str, model: Option<&str>) -> Result<()> {
    let Some(mochi) = of_thread(db, thread)? else { return Ok(()) };
    let team = mochi.config().subagents;
    let same = |route: &api::team::Profile| route.provider_id == provider && Some(&*route.model) == model;
    let is_listed = match &team.profiles[..] {
        [] => team.any_model != Some(false),
        listed => listed.iter().any(same),
    };
    if !is_listed {
        refuse!("{}", not_allowed(mochi.name(), provider, model));
    }
    Ok(())
}

/// Refuses a turn on what the person does not allow, or no longer does.
pub fn check(db: &Db, thread: &Thread) -> Result<()> {
    if !may_go_on(db, thread)? {
        let mochi = of_thread(db, thread.parent_thread_id.unwrap_or(thread.id))?;
        let name = mochi.as_ref().map_or("this mochi", |mochi| mochi.name());
        refuse!("{}", not_allowed(name, &thread.provider_id, thread.model.as_deref()));
    }
    Ok(())
}

/// Says what is refused and who decides. It may never have been allowed, so it does not speak of a withdrawal.
fn not_allowed(name: &str, provider: &str, model: Option<&str>) -> String {
    let model = model.unwrap_or("default");
    format!(
        "{name} is not allowed to use {provider}/{model}; its owner chooses its models and accounts in its settings"
    )
}

/// The same for one that nobody checked as it was asked for: that of a subagent, or over a letter.
pub fn check_turn(db: &Db, turn: &Turn) -> Result<()> {
    check(db, &on(db, turn)?)
}

/// The conversation of a turn, on what that one runs on.
fn on(db: &Db, turn: &Turn) -> Result<Thread> {
    let on = &turn.execution;
    Ok(Thread {
        provider_id: on.provider_id.clone(),
        account_id: on.account_id,
        model: on.model.clone(),
        ..db.get(turn.thread_id)?
    })
}

/// Stops what a mochi and its subagents have at work on what the person took back.
pub fn enforce(tx: &mut Tx, mochi: &Mochi) -> Result<()> {
    if tx.find::<Thread>(mochi.thread())?.is_none() {
        return Ok(());
    }
    for id in threads::family(tx, mochi.thread())? {
        for turn in turns::active(tx, id)? {
            if !may_go_on(tx, &on(tx, &turn)?)? {
                turns::stop(tx, &turn)?;
            }
        }
    }
    Ok(())
}
