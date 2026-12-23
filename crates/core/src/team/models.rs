//! The models of this machine that a child can run on.

use super::{chosen::named_by, far};
use crate::{
    App,
    error::{Result, log, refuse},
    providers::{Provider, models},
    router::Ctx,
    store::{Db, Document, View},
};
use api::{
    Time,
    accounts::{Account, AccountStatus},
    providers::{Choice, resolve},
    team::{Config, ModelChoice, Models, ModelsParams, Profile, Unavailable},
    threads::Thread,
};
use futures_util::future::join_all;
use std::{sync::Arc, time::Duration};

pub const UNREAD: &str = "models not read yet";
/// How long a list that misses a model is not asked for again: that model does not exist.
const NEW: Duration = Duration::from_secs(60);

pub async fn list(ctx: Ctx, asked: ModelsParams) -> Result<Models> {
    if let Some(machine) = &asked.machine {
        return far::there::models(ctx.app, asked.thread_id, machine).await;
    }
    let parent = ctx.app.read(|view| view.get::<Thread>(asked.thread_id))?;
    let silent = read(ctx.app, &parent, if asked.refresh { Which::All } else { Which::Unread }).await?;
    let known = ctx.app.read(|view| catalog(view, &parent))?;
    let is_silent = |known: &Unavailable| silent.iter().any(|silent| silent.provider_id == known.provider_id);
    let others = known.unavailable.into_iter().filter(|known| !is_silent(known)).collect();
    Ok(Models { unavailable: [silent.clone(), others].concat(), ..known })
}

/// Everything a child could run on, by provider.
fn catalog(view: &View, parent: &Thread) -> Result<Models> {
    let any_model = Config::of(view, parent.parent_thread_id.unwrap_or(parent.id))?.any_model != Some(false);
    let mut known = Models { any_model, choices: vec![], older: vec![], unavailable: vec![] };
    for (provider, account) in providers(view, parent)? {
        let listed =
            account.as_ref().map(|account| models::offered(view, &provider, account.id)).transpose()?.flatten();
        let (Some(account), Some(listed)) = (&account, listed) else {
            let reason = if account.is_some() { UNREAD } else { "no logged-in account" };
            known.unavailable.push(Unavailable { provider_id: provider.id.clone(), reason: reason.into() });
            continue;
        };
        let own = parent.model.as_ref().filter(|_| parent.provider_id == provider.id);
        let own = own.and_then(|model| resolve(&listed, model)).map(|(model, _)| model.id.clone());
        for model in listed {
            let current = Some(&model.id) == own.as_ref();
            let group = if model.legacy { &mut known.older } else { &mut known.choices };
            let (efforts, default_effort) =
                model.effort.map(|effort| (effort.levels, effort.default)).unwrap_or_default();
            group.push(ModelChoice {
                provider_id: provider.id.clone(),
                provider_name: provider.name.clone(),
                account_id: account.id,
                model: model.id,
                name: model.name,
                efforts: efforts.into_iter().map(|level| level.id).collect(),
                default_effort,
                speeds: model.speeds,
                aliases: model.aliases,
                media: model.media,
                current,
            });
        }
    }
    Ok(known)
}

/// The agents of this machine, each with the account that a child would use: that of its parent if it can.
fn providers(view: &View, parent: &Thread) -> Result<Vec<(Arc<Provider>, Option<Account>)>> {
    let account = |provider: &Provider| {
        if provider.id == parent.provider_id {
            return view.find::<Account>(parent.account_id);
        }
        let found = view.rows::<Account>("WHERE provider = ?1 ORDER BY rowid", [&provider.id])?;
        Ok(found.into_iter().find(|account| account.status != AccountStatus::Unauthenticated))
    };
    view.app.providers.available().into_iter().map(|provider| Ok((provider.clone(), account(&provider)?))).collect()
}

/// Everything that a child of `parent` could run on. The agents that nobody asked yet are, unless it is `enough`.
pub async fn known(app: &'static App, parent: &Thread, enough: impl Fn(&Models) -> bool) -> Result<Models> {
    let known = app.read(|view| catalog(view, parent))?;
    if enough(&known) || !known.unavailable.iter().any(|provider| provider.reason == UNREAD) {
        return Ok(known);
    }
    read(app, parent, Which::Unread).await?;
    app.read(|view| catalog(view, parent))
}

/// The same, for the model that an agent names. One that its provider does not list may be newer than the list.
pub async fn known_with(app: &'static App, parent: &Thread, model: Option<&str>) -> Result<Models> {
    let has = |known: &Models| model.is_none_or(|model| named_by(known, &parent.provider_id, model).is_ok());
    let known = known(app, parent, has).await?;
    match model.and_then(|model| model.trim().split_once('/')) {
        Some((provider, _)) if !has(&known) => {
            read(app, parent, Which::Old(provider)).await?;
            app.read(|view| catalog(view, parent))
        }
        _ => Ok(known),
    }
}

/// The same, once the agents of these choices were asked how hard they can think: some only say it of the model they are
/// on.
pub async fn known_deep(app: &'static App, parent: &Thread, choices: &[ModelChoice]) -> Result<Models> {
    let asked = choices.iter().map(async |choice| {
        let account = app.read(|view| view.get::<Account>(choice.account_id))?;
        models::hold(app, &account, &choice.model).await
    });
    for (told, choice) in join_all(asked).await.into_iter().zip(choices) {
        if let Err(error) = told {
            log!("levels of {}: {}", label(choice), error.problem().message);
        }
    }
    app.read(|view| catalog(view, parent))
}

/// Whose lists to ask for: those that nobody has yet, all of them, or that of one provider if it is not new.
#[derive(Clone, Copy)]
enum Which<'a> {
    Unread,
    All,
    Old(&'a str),
}

/// Asks agents for their models. Says which did not answer, and why.
async fn read(app: &'static App, parent: &Thread, which: Which<'_>) -> Result<Vec<Unavailable>> {
    let asked = app.read(|view| {
        let mut asked = vec![];
        for (provider, account) in providers(view, parent)? {
            let Some(account) = account.filter(|_| !models::are_fixed(&provider)) else { continue };
            let kept = models::kept(view, account.id)?;
            let is_asked = match which {
                Which::Unread => kept.is_none(),
                Which::All => true,
                Which::Old(one) => provider.id == one && kept.is_none_or(|kept| Time::now() - kept.probed_at > NEW),
            };
            if is_asked {
                asked.push(account);
            }
        }
        Ok(asked)
    })?;
    let answers = asked.into_iter().map(async |account| {
        let provider_id = account.provider_id.clone();
        let answer = models::read(app, account, false).await;
        answer.err().map(|error| Unavailable { provider_id, reason: error.problem().message })
    });
    Ok(join_all(answers).await.into_iter().flatten().collect())
}

/// How hard the model of a conversation can think, as its agent calls that.
pub fn levels(view: &View, thread: &Thread) -> Result<Vec<Choice>> {
    let provider = view.app.providers.get(&thread.provider_id)?;
    let listed = models::offered(view, &provider, thread.account_id)?.unwrap_or_default();
    let own = thread.model.as_ref().and_then(|model| resolve(&listed, model));
    Ok(own.and_then(|(model, _)| model.effort.clone()).map(|effort| effort.levels).unwrap_or_default())
}

pub fn label(choice: &ModelChoice) -> String {
    format!("{}/{}", choice.provider_id, choice.model)
}

/// Refuses a model or an effort that an agent is known not to have.
pub fn check(db: &Db, provider: &Provider, profile: &Profile) -> Result<()> {
    let Some(listed) = models::offered(db, provider, profile.account_id)? else { return Ok(()) };
    let Some((model, _)) = resolve(&listed, &profile.model) else {
        refuse!("{} has no model {}.", provider.name, profile.model);
    };
    let mut levels = model.effort.iter().flat_map(|effort| &effort.levels);
    if let Some(effort) = &profile.effort
        && !levels.any(|level| level.id == *effort)
    {
        refuse!("{} has no reasoning level {effort}.", model.name);
    }
    Ok(())
}
