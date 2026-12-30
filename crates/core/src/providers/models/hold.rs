//! What an agent only says of a model once it is on it.

use super::{are_fixed, ask, kept::Kept, patience, save};
use crate::{
    App,
    error::{Error, Result},
    store::Document,
};
use agents::{Protocol, claude};
use api::{
    Json,
    accounts::Account,
    providers::{Catalog, Model},
};
use serde_json::json;
use tokio::time::timeout;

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
    let (kept, is_wanted) = app.read(|view| {
        let kept = Kept::of(view, account.id)?;
        // This opens every conversation until it finds one.
        let sql = "SELECT 1 FROM threads WHERE data ->> 'accountId' = ?1 AND data ->> 'model' = ?2 LIMIT 1";
        let is_wanted = !kept.knows(model)? && view.one::<i64>(sql, (account.id, model))?.is_some();
        Ok((kept, is_wanted))
    })?;
    if !is_wanted {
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
    let late = || {
        Error::Because(
            format!("{} did not say what {model} takes.", provider.name),
            json!({ "says": "model-silent", "name": provider.name, "model": model }),
        )
    };
    timeout(patience(&provider.quirks), ask(app, account, Some(model.into()), None)).await.map_err(|_| late())?
}
