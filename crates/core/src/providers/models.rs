//! The models an account can use: those the agent itself lists, then those its provider's file names.
//!
//! An agent lists them as a conversation starts, so one is opened without a prompt and closed again. What it said is
//! kept: the next start of Boite shows it at once.

mod blind;
mod kept;

pub use blind::{To, blind, refuse_pictures};

use super::{Provider, origin::origin, pi};
use crate::{
    App, accounts,
    ask::{Apart, SignedIn},
    error::{Error, Result, log, refuse},
    gateway,
    logs::story,
    router::Ctx,
    store::{Db, Document, Tx},
};
use agents::{Event, Outcome, Protocol, Session, claude};
use api::{
    AccountId, Json, Time,
    accounts::Account,
    installs::CatalogsDropped,
    providers::{Catalog, Model, ProbeParams, Probed, resolve},
    threads::{PermissionMode, Thread},
};
use kept::Kept;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::timeout;

/// A list older than this is asked for again, behind the answer.
const OLD: Duration = Duration::from_secs(6 * 60 * 60);
/// How long an agent that failed to list its models is left alone, unless something of it changes.
const AGAIN: Duration = Duration::from_secs(5 * 60);
/// How long an agent has to list its models.
const PATIENCE: Duration = Duration::from_secs(60);
/// The same for Antigravity, which unpacks more than a gigabyte before it reads a line. That alone took up to 54 s on a
/// laptop with little memory left.
const UNPACKING: Duration = Duration::from_secs(90);

fn patience(quirks: &[String]) -> Duration {
    if quirks.iter().any(|quirk| quirk == "antigravity") { UNPACKING } else { PATIENCE }
}

/// Forgets what an account may run, so that the next look asks its agent.
pub fn forget(tx: &mut Tx, account: AccountId) -> Result<()> {
    Kept::forget(tx, account)
}

pub fn kept(db: &Db, account: AccountId) -> Result<Option<Catalog>> {
    Ok(Kept::of(db, account)?.catalog)
}

/// What the agent of an account said that it offers, as its codec keeps it.
pub fn offers(db: &Db, account: &Account) -> Result<Value> {
    Ok(Kept::of(db, account.id)?.offers)
}

/// A new conversation of an account said it.
pub fn learned(tx: &mut Tx, account: AccountId, offers: Value) -> Result<()> {
    let kept = Kept::of(tx, account)?;
    let is_new = kept.offers != offers && tx.find::<Account>(account)?.is_some();
    if is_new { Kept { offers, ..kept }.put(tx, account) } else { Ok(()) }
}

/// The models that the file of a provider names. A `default` alone leaves all of it to the agent.
fn named(provider: &Provider) -> impl Iterator<Item = &Model> {
    provider.models.iter().filter(|model| model.id != "default")
}

/// Whether the file of a provider is the whole list: that of an agent which lists nothing itself.
pub fn are_fixed(provider: &Provider) -> bool {
    matches!(provider.protocol, None | Some(Protocol::Dsh | Protocol::Echo)) && named(provider).next().is_some()
}

/// Refuses what the account of a conversation does not have, once its agent listed what it has.
pub fn check(db: &Tx, thread: &Thread, model: Option<&str>, effort: Option<&str>) -> Result<()> {
    let provider = db.app.providers.get(&thread.provider_id)?;
    let Some(listed) = offered(db, &provider, thread.account_id)? else { return Ok(()) };
    let found = match model {
        Some(model) => resolve(&listed, model).map(|(found, _)| found),
        None => listed.iter().find(|one| one.default),
    };
    if found.is_none() && model.is_some() {
        refuse!("the provider does not offer this model");
    }
    let levels = found.and_then(|found| found.effort.as_ref()).map(|efforts| &efforts.levels);
    let is_known = |effort: &str| levels.is_some_and(|levels| levels.iter().any(|level| level.id == effort));
    if let (Some(found), Some(effort)) = (found, effort)
        && !is_known(effort)
        && !Kept::of(db, thread.account_id)?.may_have(&provider, found)
    {
        refuse!("the model does not offer this reasoning effort");
    }
    Ok(())
}

/// The models of an account, or `None` for as long as its agent has not listed them.
pub fn offered(db: &Db, provider: &Provider, account: AccountId) -> Result<Option<Vec<Model>>> {
    if are_fixed(provider) {
        return Ok(Some(provider.models.clone()));
    }
    let Some(kept) = kept(db, account)? else { return Ok(None) };
    let mut models = kept.models.read()?;
    let more: Vec<_> = named(provider).filter(|one| models.iter().all(|model| model.id != one.id)).cloned().collect();
    models.extend(more);
    Ok(Some(models))
}

/// Those of [`offered`], or what its file names while its agent has listed nothing.
pub fn known(db: &Db, provider: &Provider, account: AccountId) -> Result<Vec<Model>> {
    Ok(offered(db, provider, account)?.unwrap_or_else(|| named(provider).cloned().collect()))
}

pub async fn probe(ctx: Ctx, asked: ProbeParams) -> Result<Catalog> {
    let app = ctx.app;
    if asked.model.as_deref() == Some("") {
        refuse!({ "field": "model", "expected": "a non-empty string" }, "model must be a non-empty string when given");
    }
    let provider = app.providers.get(&asked.provider_id)?;
    let (account, kept) =
        app.read(|view| Ok((view.get::<Account>(asked.account_id)?, Kept::of(view, asked.account_id)?)))?;
    if account.provider_id != provider.id {
        refuse!("The account {} is not one of {}.", account.label, provider.name);
    }
    provider.is_on()?;
    // The gateway that serves an agent says its models without it.
    if gateway::is_needed(&provider) {
        gateway::check(app, &provider, asked.refresh).await?;
    } else if !app.read(|view| gateway::of(view, &provider))?.is_some_and(|gateway| gateway.lists()) {
        provider.runnable()?;
    }
    if are_fixed(&provider) {
        return Ok(Catalog { models: Json::new(&provider.models), probed_at: Time::now() });
    }
    let about = account.clone();
    let catalog = match kept.catalog.clone() {
        Some(catalog) if !asked.refresh => {
            if asked.revalidate || is_due(app, &provider, &account, &kept, catalog.probed_at) {
                tokio::spawn(async move {
                    if let Err(error) = read(app, account, false).await {
                        log!("models of {}: {}", provider.name, error.problem().message);
                    }
                });
            }
            catalog
        }
        _ => read(app, account, false).await?,
    };
    match asked.model {
        Some(model) => Ok(hold(app, &about, &model).await?.unwrap_or(catalog)),
        None => Ok(catalog),
    }
}

/// Whether the agent is to be asked behind the list it gave last.
fn is_due(app: &App, provider: &Provider, account: &Account, kept: &Kept, probed_at: Time) -> bool {
    let now = origin(provider, account);
    match app.providers.unread.lock().get(&account.id) {
        Some((at, before)) if *before == now => at.elapsed() >= AGAIN,
        _ => kept.origin != Some(now) || Time::now() - probed_at > OLD,
    }
}

/// Asks the gateway that serves the agent, then the agent, unless they were being asked already: whoever comes
/// meanwhile gets the same answer.
pub async fn read(app: &'static App, account: Account, sign_in: bool) -> Result<Catalog> {
    read_from(app, account, sign_in, None).await
}

/// The same after a sign-in. The agent where it took place is there to say them, where another would have to start.
pub async fn read_signed_in(app: &'static App, account: Account, agent: Option<SignedIn>) -> Result<Catalog> {
    if agent.is_some()
        && let Ok(catalog) = read_from(app, account.clone(), true, agent).await
    {
        return Ok(catalog);
    }
    read(app, account, true).await
}

async fn read_from(app: &'static App, account: Account, sign_in: bool, mut agent: Option<SignedIn>) -> Result<Catalog> {
    let last = || app.read(|view| kept(view, account.id));
    let before = last()?.map(|kept| kept.probed_at);
    let _turn = app.providers.asking.lock(account.id).await;
    if let Some(kept) = last()?.filter(|kept| Some(kept.probed_at) != before) {
        return Ok(kept);
    }
    let mut from = String::new();
    // What changes while the agent reads it is of neither time: that is read once more, by a new agent.
    for _ in 0..2 {
        let provider = app.providers.get(&account.provider_id)?;
        accounts::prepare(app, &provider, &account);
        from = origin(&provider, &account);
        let listed = list(app, &provider, &account, agent.take()).await;
        if origin(&provider, &account) == from {
            let done = listed.and_then(|listed| listed.keep(app, &provider, &account, &from, sign_in));
            note(app, account.id, &from, done.as_ref().is_ok_and(|(_, is_whole)| *is_whole));
            return done.map(|(catalog, _)| catalog);
        }
    }
    note(app, account.id, &from, false);
    refuse!("the agent or its model configuration changed twice during discovery; refresh models")
}

fn note(app: &App, account: AccountId, from: &str, is_read: bool) {
    let mut unread = app.providers.unread.lock();
    if is_read {
        unread.remove(&account);
    } else {
        unread.insert(account, (Instant::now(), from.into()));
    }
}

/// What an agent and its gateway answered.
struct Listed {
    /// `None` when only the gateway did.
    models: Option<Vec<Model>>,
    route: Option<String>,
}

async fn list(app: &'static App, provider: &Provider, account: &Account, agent: Option<SignedIn>) -> Result<Listed> {
    let served = gateway::find(app, provider).await?;
    let lists = served.as_ref().filter(|gateway| gateway.lists());
    if let Some(gateway) = lists {
        gateway.list(app, provider).await?;
    }
    let route = served.as_ref().map(|gateway| gateway.route());
    let patience = patience(&provider.quirks);
    let late = || Error::Refused(format!("{} did not list its models within {} s.", provider.name, patience.as_secs()));
    let is_free = pi::is_free(app, provider, account);
    match timeout(patience, ask(app, account, None, agent)).await.map_err(|_| late()).flatten() {
        // Before it started and still: what it ran was its own choice.
        Ok(models) if is_free && pi::is_free(app, provider, account) => {
            Ok(Listed { models: Some(blind::with_blind(provider, models)), route })
        }
        // Its own list is a bonus here: that of the gateway is enough to work.
        Err(error) if lists.is_some() => {
            log!("models of {}: {}", provider.name, error.problem().message);
            Ok(Listed { models: None, route })
        }
        models => Ok(Listed { models: Some(models?), route }),
    }
}

impl Listed {
    /// Also tells whether all that lists models did.
    fn keep(
        self,
        app: &'static App,
        provider: &Provider,
        account: &Account,
        from: &str,
        sign_in: bool,
    ) -> Result<(Catalog, bool)> {
        let is_whole = self.models.is_some();
        let catalog = app.write(|tx| {
            if gateway::of(tx, provider)?.map(|now| now.route()) != self.route {
                refuse!("{} has its models from somewhere else since. Ask for them again.", provider.name);
            }
            if is_whole {
                // A new look: what was asked beside the list before may have changed too.
                Kept { asked: BTreeSet::new(), ..Kept::of(tx, account.id)? }.put(tx, account.id)?;
            }
            keep(tx, account, self.models, from.into(), sign_in)
        })?;
        Ok((catalog, is_whole))
    }
}

/// What an agent only says of a model once it is on it. Gives the list as it is then, or `None` where there is nothing to
/// hear.
pub async fn hold(app: &'static App, account: &Account, model: &str) -> Result<Option<Catalog>> {
    let provider = app.providers.get(&account.provider_id)?;
    let model = if provider.protocol == Some(Protocol::Claude) { claude::name(model) } else { model };
    let is_its_own = model.starts_with("claude-") && !model.contains('/');
    match provider.protocol {
        _ if are_fixed(&provider) => Ok(None),
        Some(Protocol::Claude) if is_its_own => hold_older(app, account, model).await,
        Some(Protocol::Acp) => hold_levels(app, account, model).await,
        _ => Ok(None),
    }
}

/// An agent of the protocol says the levels of the model it is on alone. Those of another take a conversation of its own.
async fn hold_levels(app: &'static App, account: &Account, model: &str) -> Result<Option<Catalog>> {
    let _turn = app.providers.asking.lock(account.id).await;
    let kept = app.read(|view| Kept::of(view, account.id))?;
    let listed = kept.catalog.as_ref().map(|list| list.models.read()).transpose()?.unwrap_or_default();
    if kept.asked.contains(model) || !listed.iter().any(|known| known.id == model) {
        return Ok(kept.catalog);
    }
    let told = ask_on(app, account, model).await?;
    app.write(|tx| {
        let mut kept = Kept::of(tx, account.id)?;
        kept.asked.insert(model.into());
        let Some(Catalog { models, probed_at }) = kept.catalog.clone() else { return Ok(None) };
        let mut models = models.read()?;
        let effort = told.into_iter().find(|known| known.id == model).and_then(|known| known.effort);
        if let Some(model) = models.iter_mut().find(|known| known.id == model).filter(|_| effort.is_some()) {
            model.effort = effort;
        }
        save(tx, account, kept, Catalog { models: Json::new(&models), probed_at }, false).map(Some)
    })
}

/// Claude Code still runs a model that its list dropped, and says what it takes only when it starts on it. That is read
/// for a model some conversation is on, so that its effort and its speed can still change: any other is for the list to
/// offer.
async fn hold_older(app: &'static App, account: &Account, model: &str) -> Result<Option<Catalog>> {
    let _turn = app.providers.asking.lock(account.id).await;
    let (kept, is_used) = app.read(|view| {
        let sql = "SELECT 1 FROM threads WHERE data ->> 'accountId' = ?1 AND data ->> 'model' = ?2 LIMIT 1";
        let used = view.one::<i64>(sql, (account.id, model))?;
        Ok((Kept::of(view, account.id)?, used.is_some()))
    })?;
    if !is_used || kept.knows(model)? {
        return Ok(kept.catalog);
    }
    let listed = ask_on(app, account, model).await?;
    let Some(row) = listed.into_iter().find(|known| known.id == model) else { return Ok(kept.catalog) };
    app.write(|tx| {
        let mut kept = Kept::of(tx, account.id)?;
        kept.held.push(row);
        let Some(Catalog { models, probed_at }) = kept.catalog.clone() else { return Ok(None) };
        let models = kept.with_held(models.read()?);
        save(tx, account, kept, Catalog { models: Json::new(&models), probed_at }, false).map(Some)
    })
}

/// The list of an agent that is started on a model.
async fn ask_on(app: &'static App, account: &Account, model: &str) -> Result<Vec<Model>> {
    let provider = app.providers.get(&account.provider_id)?;
    let late = || Error::Refused(format!("{} did not say what {model} takes.", provider.name));
    timeout(patience(&provider.quirks), ask(app, account, Some(model.into()), None)).await.map_err(|_| late())?
}

async fn ask(
    app: &'static App,
    account: &Account,
    model: Option<String>,
    agent: Option<SignedIn>,
) -> Result<Vec<Model>> {
    // To list them, Muse needs neither its files nor a shell, and can be started without.
    let is_muse = app.providers.get(&account.provider_id)?.protocol == Some(Protocol::Muse);
    let permission_mode = if is_muse { PermissionMode::Plan } else { PermissionMode::default() };
    let wanted = Session { model, private: true, look: true, permission_mode, ..Session::default() };
    let mut agent = match agent {
        Some(agent) => Apart::signed_in(app, account, wanted, agent)?,
        None => Apart::start(app, account, wanted)?,
    };
    loop {
        match agent.next().await? {
            Event::Offers(offers) => app.write(|tx| learned(tx, account.id, offers))?,
            Event::Log(level, text) => story::told(level, "agents", "agent", text, Value::Null),
            Event::Models(models) => return Ok(models),
            Event::Done(Outcome::Failed { message, .. }) => refuse!("{message}"),
            _ => {}
        }
    }
}

/// A conversation listed them as it started. Claude Code puts the model it is started on in that list, whether it still
/// offers it or not.
pub fn heard(tx: &mut Tx, account: &Account, models: Vec<Model>, on: Option<&str>) -> Result<()> {
    let provider = tx.app.providers.get(&account.provider_id)?;
    if provider.protocol != Some(Protocol::Claude) || on.is_none() {
        keep(tx, account, Some(models), origin(&provider, account), false)?;
    }
    Ok(())
}

/// A list starts with the model of the person's own settings, for an agent whose file names one.
fn with_own(provider: &Provider, mut listed: Vec<Model>) -> Vec<Model> {
    let is_own = |model: &&Model| model.id == "default";
    if let (Some(own), None) = (provider.models.iter().find(is_own), listed.iter().find(is_own)) {
        let default = !listed.iter().any(|model| model.default);
        listed.insert(0, Model { default, ..own.clone() });
    }
    listed
}

/// An agent listed what it offers an account, or did not and its gateway did.
fn keep(tx: &mut Tx, account: &Account, models: Option<Vec<Model>>, from: String, sign_in: bool) -> Result<Catalog> {
    let mut kept = Kept { origin: Some(from), ..Kept::of(tx, account.id)? };
    let provider = tx.app.providers.get(&account.provider_id)?;
    // A gateway alone has no word on the settings of an agent that did not answer.
    let models = match models {
        Some(listed) => {
            kept.asked.extend(listed.iter().filter(|model| model.effort.is_some()).map(|model| model.id.clone()));
            Some(with_own(&provider, kept.with_efforts(&provider, listed)?))
        }
        None => None,
    };
    let models = match gateway::of(tx, &provider)? {
        Some(gateway) => {
            kept.own = models.unwrap_or(kept.own);
            gateway.join(tx, kept.own.clone())?
        }
        None => {
            kept.own = vec![];
            models.unwrap_or_default()
        }
    };
    let catalog = Catalog { models: Json::new(&kept.with_held(models)), probed_at: tx.now };
    save(tx, account, kept, catalog, sign_in)
}

fn save(tx: &mut Tx, account: &Account, kept: Kept, catalog: Catalog, sign_in: bool) -> Result<Catalog> {
    let known = kept.catalog.as_ref().is_some_and(|kept| kept.models.text() == catalog.models.text());
    Kept { catalog: Some(catalog.clone()), ..kept }.put(tx, account.id)?;
    if !known || sign_in {
        tx.emit(&Probed {
            provider_id: account.provider_id.clone(),
            account_id: account.id,
            models: catalog.models.clone(),
            probed_at: catalog.probed_at,
            sign_in: sign_in.then_some(true),
        });
    }
    Ok(catalog)
}

/// Another file, or another release of its program, is another list.
pub fn drop_changed(tx: &mut Tx, before: &[Arc<Provider>], now: &[Arc<Provider>]) -> Result<()> {
    let differs = |one: &Provider, other: &Provider| {
        let made_of = |of: &Provider| (of.found.program.clone(), of.found.date);
        one.id == other.id && (one.text != other.text || made_of(one) != made_of(other))
    };
    let changed = now.iter().filter(|now| before.iter().any(|before| differs(before, now)));
    let provider_ids: Vec<String> = changed.map(|provider| provider.id.clone()).collect();
    for id in &provider_ids {
        let sql = "DELETE FROM documents WHERE id IN (SELECT 'models/' || id FROM accounts WHERE provider = ?1)";
        tx.execute(sql, [id])?;
    }
    if !provider_ids.is_empty() {
        tx.emit(&CatalogsDropped { provider_ids });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_that_unpacks_itself_has_longer() {
        assert_eq!(patience(&[]), Duration::from_secs(60));
        assert_eq!(patience(&["antigravity".into()]), Duration::from_secs(90));
    }
}
