//! The models an account can use: those its provider's file names, or else those the agent itself lists.
//!
//! An agent lists them as a conversation starts, so one is opened without a prompt and closed again. What it said is
//! kept: the next start of Boite shows it at once.

use super::Provider;
use crate::{
    App,
    ask::Apart,
    error::{Error, Result, log, refuse},
    gateway,
    router::Ctx,
    store::{Db, Document, Tx},
};
use agents::{Event, Outcome, Protocol, Session};
use api::{
    AccountId, Json, Time,
    accounts::Account,
    installs::CatalogsDropped,
    providers::{Catalog, Model, ProbeParams, Probed},
    threads::Thread,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::time::timeout;

/// A list older than this is asked for again, behind the answer.
const OLD: Duration = Duration::from_secs(6 * 60 * 60);
/// How long an agent has to list its models. Some unpack themselves first.
const PATIENCE: Duration = Duration::from_secs(60);

/// What is kept for an account. A list alone, as it was kept while every model of Claude Code started at `high`, is not
/// read: nothing in it tells that level from one that a gateway named.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    catalog: Option<Catalog>,
    /// What Claude Code said of the models it no longer lists, each as it was started on it.
    held: Vec<Model>,
    /// What the codec of its agent keeps of what the agent offers.
    offers: Value,
    /// The models whose levels its agent was asked for since it was asked for the list: what it says none for has none.
    asked: BTreeSet<String>,
}

impl Kept {
    /// A list with the held ones: at the end as older ones, or for what the list does not say of them.
    fn with_held(&self, mut listed: Vec<Model>) -> Vec<Model> {
        for held in self.held.iter().cloned() {
            match listed.iter_mut().find(|model| model.id == held.id) {
                Some(model) if model.effort.is_none() => (model.effort, model.speeds) = (held.effort, held.speeds),
                Some(_) => {}
                None => listed.push(Model { legacy: true, ..held }),
            }
        }
        listed
    }

    /// An agent of the protocol says the levels of the model it is on alone: those it said before of the others stand. The
    /// row that a file has for the agent's own choice comes first, and says nothing of which one that is.
    fn with_efforts(&self, provider: &Provider, mut listed: Vec<Model>) -> Result<Vec<Model>> {
        if provider.protocol != Some(Protocol::Acp) || listed.is_empty() {
            return Ok(listed);
        }
        let before = self.catalog.as_ref().map(|kept| kept.models.read()).transpose()?.unwrap_or_default();
        for model in listed.iter_mut().filter(|model| model.effort.is_none()) {
            model.effort = before.iter().find(|before| before.id == model.id).and_then(|before| before.effort.clone());
        }
        listed.retain(|model| provider.models.iter().all(|row| row.id != model.id));
        let own = provider.models.iter().map(|row| Model { default: false, ..row.clone() });
        Ok(own.chain(listed).collect())
    }

    /// Whether the list has a model with its levels, or Claude Code said that it has none.
    fn knows(&self, model: &str) -> Result<bool> {
        let listed = self.catalog.as_ref().map(|list| list.models.read()).transpose()?.unwrap_or_default();
        let is_told = |known: &Model| known.id == model && known.effort.is_some();
        Ok(listed.iter().any(is_told) || self.held.iter().any(|held| held.id == model))
    }
}

impl Document for Kept {
    const NAME: &'static str = "models";
    type Id = AccountId;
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

/// What sees no images, when an agent does not or this model of it.
pub fn blind(db: &Db, provider: &Provider, account: AccountId, model: Option<&str>) -> Result<Option<String>> {
    if !provider.can("images") {
        return Ok(Some(provider.name.clone()));
    }
    let listed = kept(db, account)?.map_or(Ok(vec![]), |kept| kept.models.read())?;
    let blind = |found: &&Model| Some(&*found.id) == model && found.images == Some(false);
    Ok(provider.models.iter().chain(&listed).find(blind).map(|model| model.name.clone()))
}

/// Whether the file of a provider names its models. One that only has a `default` leaves the list to the agent.
pub fn are_named(provider: &Provider) -> bool {
    provider.models.iter().any(|model| model.id != "default")
}

/// Refuses what the account of a conversation does not have, once its agent listed what it has.
pub fn check(db: &Tx, thread: &Thread, model: Option<&str>, effort: Option<&str>) -> Result<()> {
    let provider = db.app.providers.get(&thread.provider_id)?;
    let Some(listed) = offered(db, &provider, thread.account_id)? else { return Ok(()) };
    let found = listed.iter().find(|one| model.map_or(one.default, |model| one.id == model));
    if found.is_none() && model.is_some() {
        refuse!("the provider does not offer this model");
    }
    let levels = found.and_then(|found| found.effort.as_ref()).map(|efforts| &efforts.levels);
    let is_known = |effort: &str| levels.is_some_and(|levels| levels.iter().any(|level| level.id == effort));
    if found.is_some() && effort.is_some_and(|effort| !is_known(effort)) {
        refuse!("the model does not offer this reasoning effort");
    }
    Ok(())
}

/// The models of an account, or `None` for as long as its agent has not listed them.
pub fn offered(db: &Db, provider: &Provider, account: AccountId) -> Result<Option<Vec<Model>>> {
    if are_named(provider) {
        return Ok(Some(provider.models.clone()));
    }
    Ok(kept(db, account)?.map(|kept| kept.models.read()).transpose()?)
}

pub async fn probe(ctx: Ctx, asked: ProbeParams) -> Result<Catalog> {
    let app = ctx.app;
    let provider = app.providers.get(&asked.provider_id)?;
    let (account, kept) =
        app.read(|view| Ok((view.get::<Account>(asked.account_id)?, kept(view, asked.account_id)?)))?;
    if account.provider_id != provider.id {
        refuse!("The account {} is not one of {}.", account.label, provider.name);
    }
    provider.runnable()?;
    if are_named(&provider) {
        return Ok(Catalog { models: Json::new(&provider.models), probed_at: Time::now() });
    }
    let about = account.clone();
    let catalog = match kept {
        Some(kept) if !asked.refresh => {
            let is_of_another = provider.found.date.is_some_and(|date| date > kept.probed_at);
            if asked.revalidate || is_of_another || Time::now() - kept.probed_at > OLD {
                tokio::spawn(async move {
                    if let Err(error) = read(app, account, false).await {
                        log!("models of {}: {}", provider.name, error.problem().message);
                    }
                });
            }
            kept
        }
        _ => read(app, account, false).await?,
    };
    match asked.model {
        Some(model) => Ok(hold(app, &about, &model).await?.unwrap_or(catalog)),
        None => Ok(catalog),
    }
}

/// Asks the gateway that serves the agent, then the agent, unless they were being asked already: whoever comes
/// meanwhile gets the same answer.
pub async fn read(app: &'static App, account: Account, sign_in: bool) -> Result<Catalog> {
    let since = Time::now();
    let _turn = app.providers.asking.lock(account.id).await;
    if let Some(kept) = app.read(|view| kept(view, account.id))?.filter(|kept| kept.probed_at >= since) {
        return Ok(kept);
    }
    let provider = app.providers.get(&account.provider_id)?;
    let served = app.read(|view| gateway::of(view, &provider))?;
    let lists = served.as_ref().filter(|gateway| gateway.lists());
    if let Some(gateway) = lists {
        gateway.list(app).await?;
    }
    let late = || Error::Refused(format!("{} did not list its models within {} s.", provider.name, PATIENCE.as_secs()));
    let models = match timeout(PATIENCE, ask(app, &account, None)).await.map_err(|_| late()).flatten() {
        // Its own list is a bonus here: that of the gateway is enough to work.
        Err(error) if lists.is_some() => {
            log!("models of {}: {}", provider.name, error.problem().message);
            vec![]
        }
        models => models?,
    };
    app.write(|tx| {
        if gateway::of(tx, &provider)?.map(|now| now.route()) != served.as_ref().map(|gateway| gateway.route()) {
            refuse!("{} has its models from somewhere else since. Ask for them again.", provider.name);
        }
        // A new look: what was asked beside the list before may have changed too.
        let kept = Kept { asked: BTreeSet::new(), ..Kept::of(tx, account.id)? };
        kept.put(tx, account.id)?;
        keep(tx, &account, models, sign_in)
    })
}

/// What an agent only says of a model once it is on it. Gives the list as it is then, or `None` where there is nothing to
/// hear.
pub async fn hold(app: &'static App, account: &Account, model: &str) -> Result<Option<Catalog>> {
    let provider = app.providers.get(&account.provider_id)?;
    let is_its_own = model.starts_with("claude-") && !model.contains('/');
    match provider.protocol {
        _ if are_named(&provider) => Ok(None),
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
    let name = app.providers.get(&account.provider_id)?.name.clone();
    let late = || Error::Refused(format!("{name} did not say what {model} takes."));
    timeout(PATIENCE, ask(app, account, Some(model.into()))).await.map_err(|_| late())?
}

async fn ask(app: &'static App, account: &Account, model: Option<String>) -> Result<Vec<Model>> {
    let mut agent = Apart::start(app, account, Session { model, private: true, look: true, ..Session::default() })?;
    loop {
        match agent.next().await? {
            Event::Offers(offers) => app.write(|tx| learned(tx, account.id, offers))?,
            Event::Models(models) => return Ok(models),
            Event::Done(Outcome::Failed { message, .. }) => refuse!("{message}"),
            _ => {}
        }
    }
}

/// The model that does small things for the core: the newest of the smallest family an account has. `None` leaves it to
/// the agent.
pub fn small(db: &Db, provider: &Provider, protocol: Protocol, account: AccountId) -> Result<Option<String>> {
    let (families, otherwise): (&[&str], _) = match protocol {
        Protocol::Claude => (&["haiku"], "haiku"),
        Protocol::Codex => (&["luna", "mini"], "gpt-6-luna"),
        Protocol::Acp | Protocol::Echo | Protocol::Muse => return Ok(None),
    };
    let listed = kept(db, account)?.map(|kept| kept.models.read()).transpose()?;
    let listed = listed.unwrap_or_else(|| provider.models.clone());
    let of = |family: &&str| newest(&listed, |id| id.split('-').any(|word| word == *family));
    Ok(Some(families.iter().find_map(of).unwrap_or(otherwise).into()))
}

/// The newest of the models that `is_one` says yes to, but for a variant such as `[1m]`.
pub fn newest<'a>(listed: impl IntoIterator<Item = &'a Model>, is_one: impl Fn(&str) -> bool) -> Option<&'a str> {
    let ids = listed.into_iter().map(|model| &*model.id);
    ids.filter(|id| !id.contains('[') && is_one(id)).max_by_key(|id| version(id))
}

/// The numbers in the name of a model, but for the date of its release.
fn version(id: &str) -> Vec<u32> {
    let numbers = id.split(|letter: char| !letter.is_ascii_digit()).filter(|number| number.len() != 8);
    numbers.filter_map(|number| number.parse().ok()).collect()
}

/// A conversation listed them as it started. Claude Code puts the model it is started on in that list, whether it still
/// offers it or not.
pub fn heard(tx: &mut Tx, account: &Account, models: Vec<Model>, on: Option<&str>) -> Result<()> {
    let provider = tx.app.providers.get(&account.provider_id)?;
    if provider.protocol != Some(Protocol::Claude) || on.is_none() {
        keep(tx, account, models, false)?;
    }
    Ok(())
}

/// An agent listed what it offers an account.
fn keep(tx: &mut Tx, account: &Account, models: Vec<Model>, sign_in: bool) -> Result<Catalog> {
    let provider = tx.app.providers.get(&account.provider_id)?;
    let models = match gateway::of(tx, &provider)? {
        Some(gateway) => gateway.join(tx, models)?,
        None => models,
    };
    let mut kept = Kept::of(tx, account.id)?;
    kept.asked.extend(models.iter().filter(|model| model.effort.is_some()).map(|model| model.id.clone()));
    let models = kept.with_efforts(&provider, models)?;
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
    use super::{Kept, version};
    use api::providers::{Choice, Efforts, Model};

    #[test]
    fn a_later_model_has_a_larger_number() {
        assert!(version("claude-haiku-5-5") > version("claude-haiku-4-5-20251001"));
        assert!(version("gpt-6-luna") > version("gpt-5.6-luna"));
    }

    #[test]
    fn a_held_model_is_an_older_one_or_fills_what_the_list_does_not_say() {
        let effort = || Some(Efforts { levels: ["low", "max"].map(Choice::named).into(), default: None });
        let model = |id: &str, effort| Model { id: id.into(), effort, ..Model::default() };
        let kept = Kept { held: ["a", "b", "c"].map(|id| model(id, effort())).into(), ..Kept::default() };
        let listed = vec![model("a", None), model("b", Some(Efforts { levels: vec![], default: None }))];
        let shown = kept.with_held(listed).into_iter().map(|model| {
            let levels = model.effort.map(|effort| effort.levels.len());
            (model.id, model.legacy, levels)
        });
        let expected = [("a", false, Some(2)), ("b", false, Some(0)), ("c", true, Some(2))];
        assert_eq!(shown.collect::<Vec<_>>(), expected.map(|(id, legacy, levels)| (id.to_string(), legacy, levels)));
    }

    #[test]
    fn a_list_of_the_time_when_every_model_started_high_is_read_again() {
        let old = r#"{ "models": [{ "id": "claude-opus-5-6", "name": "Opus 5.6" }], "probedAt": 1797898000000 }"#;
        assert!(serde_json::from_str::<Kept>(old).unwrap().catalog.is_none());
    }
}
