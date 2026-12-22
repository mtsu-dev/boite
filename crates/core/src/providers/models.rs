//! The models an account can use: those its provider's file names, or else those the agent itself lists.
//!
//! An agent lists them as a conversation starts, so one is opened without a prompt and closed again. What it said is
//! kept: the next start of Boite shows it at once.

use super::Provider;
use crate::{
    App,
    ask::Apart,
    error::{Result, log, refuse},
    router::Ctx,
    store::{Db, Tx},
};
use agents::{Event, Protocol, Session};
use api::{
    AccountId, Json, Time,
    accounts::Account,
    installs::CatalogsDropped,
    providers::{Catalog, Model, ProbeParams, Probed},
};
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;

/// A list older than this is asked for again, behind the answer.
const OLD: Duration = Duration::from_secs(6 * 60 * 60);
/// How long an agent has to list its models. Some unpack themselves first.
const PATIENCE: Duration = Duration::from_secs(60);

pub fn document(account: AccountId) -> String {
    format!("models:{account}")
}

pub fn kept(db: &Db, account: AccountId) -> Result<Option<Catalog>> {
    db.document(&document(account))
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
    match kept {
        Some(kept) if !asked.refresh => {
            let is_of_another = provider.found.date.is_some_and(|date| date > kept.probed_at);
            if asked.revalidate || is_of_another || Time::now() - kept.probed_at > OLD {
                tokio::spawn(async move {
                    if let Err(error) = read(app, account, false).await {
                        log!("models of {}: {}", provider.name, error.problem().message);
                    }
                });
            }
            Ok(kept)
        }
        _ => read(app, account, false).await,
    }
}

/// Asks the agent, unless it was being asked already: whoever comes meanwhile gets the same answer.
pub async fn read(app: &'static App, account: Account, sign_in: bool) -> Result<Catalog> {
    let since = Time::now();
    let turn = app.providers.asking.lock().entry(account.id).or_default().clone();
    let _turn = turn.lock().await;
    if let Some(kept) = app.read(|view| kept(view, account.id))?.filter(|kept| kept.probed_at >= since) {
        return Ok(kept);
    }
    let provider = app.providers.get(&account.provider_id)?;
    let Ok(models) = timeout(PATIENCE, ask(app, &provider, &account)).await else {
        refuse!("{} did not list its models within {} s.", provider.name, PATIENCE.as_secs());
    };
    let models = models?;
    app.write(|tx| keep(tx, &account, &models, sign_in))
}

async fn ask(app: &App, provider: &Provider, account: &Account) -> Result<Vec<Model>> {
    let mut agent = Apart::start(app, provider, account, Session::default())?;
    loop {
        if let Event::Models(models) = agent.next().await? {
            return Ok(models);
        }
    }
}

/// The model that does small things for the core: the newest of the smallest family an account has. `None` leaves it to
/// the agent.
pub fn small(db: &Db, provider: &Provider, protocol: Protocol, account: AccountId) -> Result<Option<String>> {
    let (families, otherwise): (&[&str], _) = match protocol {
        Protocol::Claude => (&["haiku"], "haiku"),
        Protocol::Codex => (&["luna", "mini"], "gpt-6-luna"),
        Protocol::Acp | Protocol::Echo => return Ok(None),
    };
    let listed = kept(db, account)?.map(|kept| kept.models.read()).transpose()?;
    let listed = listed.unwrap_or_else(|| provider.models.clone());
    let newest = |family: &&str| {
        let is_one = |id: &&str| !id.contains('[') && id.split('-').any(|word| word == *family);
        listed.iter().map(|model| &*model.id).filter(is_one).max_by_key(|id| version(id))
    };
    Ok(Some(families.iter().find_map(newest).unwrap_or(otherwise).into()))
}

/// The numbers in the name of a model, but for the date of its release.
fn version(id: &str) -> Vec<u32> {
    let numbers = id.split(|letter: char| !letter.is_ascii_digit()).filter(|number| number.len() != 8);
    numbers.filter_map(|number| number.parse().ok()).collect()
}

/// An agent listed its models, whether it was asked or not.
pub fn keep(tx: &mut Tx, account: &Account, models: &[Model], sign_in: bool) -> Result<Catalog> {
    let catalog = Catalog { models: Json::new(&models.to_vec()), probed_at: tx.now };
    let known = kept(tx, account.id)?.is_some_and(|kept| kept.models.text() == catalog.models.text());
    tx.put_document(&document(account.id), &catalog)?;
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
        let sql = "DELETE FROM documents WHERE id IN (SELECT 'models:' || id FROM accounts WHERE provider = ?1)";
        tx.execute(sql, [id])?;
    }
    if !provider_ids.is_empty() {
        tx.emit(&CatalogsDropped { provider_ids });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn a_later_model_has_a_larger_number() {
        assert!(version("claude-haiku-5-5") > version("claude-haiku-4-5-20251001"));
        assert!(version("gpt-6-luna") > version("gpt-5.6-luna"));
    }
}
