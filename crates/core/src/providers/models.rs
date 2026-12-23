//! The models an account can use: those the agent itself lists, then those its provider's file names.
//!
//! An agent lists them as a conversation starts, so one is opened without a prompt and closed again. What it said is
//! kept: the next start of Boite shows it at once.

use super::{Provider, pi};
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
    threads::{PermissionMode, Thread},
};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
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

/// What sees no images, when an agent does not or this model of it.
pub fn blind(db: &Db, provider: &Provider, account: &Account, on: (Option<&str>, &str)) -> Result<Option<String>> {
    let (model, cwd) = on;
    if !provider.can("images") {
        return Ok(Some(provider.name.clone()));
    }
    let own = provider.env(account.isolation_dir.as_deref());
    let is_true = |kept: &Catalog| provider.protocol != Some(Protocol::Pi) || !pi::changed(&own, cwd, kept.probed_at);
    let listed = kept(db, account.id)?.filter(is_true).map_or(Ok(vec![]), |kept| kept.models.read())?;
    let blind = |found: &&Model| Some(&*found.id) == model && found.images == Some(false);
    Ok(provider.models.iter().chain(&listed).find(blind).map(|model| model.name.clone()))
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
    let provider = app.providers.get(&asked.provider_id)?;
    let (account, kept) =
        app.read(|view| Ok((view.get::<Account>(asked.account_id)?, kept(view, asked.account_id)?)))?;
    if account.provider_id != provider.id {
        refuse!("The account {} is not one of {}.", account.label, provider.name);
    }
    provider.runnable()?;
    if provider.protocol == Some(Protocol::Dsh) {
        gateway::dsh::check(app, &provider).await?;
    }
    if are_fixed(&provider) {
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
        keep(tx, &account, models, sign_in)
    })
}

/// Claude Code still runs a model that its list dropped, and says what it takes only when it starts on it. That is read
/// for a model some conversation is on, so that its effort and its speed can still change: any other is for the list to
/// offer. Gives the list as it is then, or `None` where nothing is held.
pub async fn hold(app: &'static App, account: &Account, model: &str) -> Result<Option<Catalog>> {
    let provider = app.providers.get(&account.provider_id)?;
    let is_its_own = model.starts_with("claude-") && !model.contains('/');
    if provider.protocol != Some(Protocol::Claude) || !is_its_own {
        return Ok(None);
    }
    let _turn = app.providers.asking.lock(account.id).await;
    let (kept, is_used) = app.read(|view| {
        let sql = "SELECT 1 FROM threads WHERE data ->> 'accountId' = ?1 AND data ->> 'model' = ?2 LIMIT 1";
        let used = view.one::<i64>(sql, (account.id, model))?;
        Ok((Kept::of(view, account.id)?, used.is_some()))
    })?;
    if !is_used || kept.knows(model)? {
        return Ok(kept.catalog);
    }
    let late = || Error::Refused(format!("{} did not say what {model} takes.", provider.name));
    let listed = timeout(PATIENCE, ask(app, account, Some(model.into()))).await.map_err(|_| late())??;
    let Some(row) = listed.into_iter().find(|known| known.id == model) else { return Ok(kept.catalog) };
    app.write(|tx| {
        let mut kept = Kept::of(tx, account.id)?;
        kept.held.push(row);
        let Some(Catalog { models, probed_at }) = kept.catalog.clone() else { return Ok(None) };
        let models = kept.with_held(models.read()?);
        save(tx, account, kept, Catalog { models: Json::new(&models), probed_at }, false).map(Some)
    })
}

async fn ask(app: &'static App, account: &Account, model: Option<String>) -> Result<Vec<Model>> {
    // To list them, Muse needs neither its files nor a shell, and can be started without.
    let is_muse = app.providers.get(&account.provider_id)?.protocol == Some(Protocol::Muse);
    let permission_mode = if is_muse { PermissionMode::Plan } else { PermissionMode::default() };
    let wanted = Session { model, private: is_muse, permission_mode, ..Session::default() };
    let mut agent = Apart::start(app, account, wanted)?;
    loop {
        match agent.next().await? {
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
        Protocol::Acp | Protocol::Dsh | Protocol::Echo | Protocol::Muse | Protocol::Pi => return Ok(None),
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

/// A list starts with the model of the person's own settings, for an agent whose file names one.
fn with_own(provider: &Provider, mut listed: Vec<Model>) -> Vec<Model> {
    let is_own = |model: &&Model| model.id == "default";
    if let (Some(own), None) = (provider.models.iter().find(is_own), listed.iter().find(is_own)) {
        let default = !listed.iter().any(|model| model.default);
        listed.insert(0, Model { default, ..own.clone() });
    }
    listed
}

/// An agent listed what it offers an account.
fn keep(tx: &mut Tx, account: &Account, models: Vec<Model>, sign_in: bool) -> Result<Catalog> {
    let provider = tx.app.providers.get(&account.provider_id)?;
    let models = match gateway::of(tx, &provider)? {
        Some(gateway) => gateway.join(tx, models)?,
        None => models,
    };
    let models = with_own(&provider, models);
    let kept = Kept::of(tx, account.id)?;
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
        let kept = Kept { held: ["a", "b", "c"].map(|id| model(id, effort())).into(), catalog: None };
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
