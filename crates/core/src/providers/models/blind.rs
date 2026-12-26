//! What takes no pictures, told before one is sent.

use super::{kept::Kept, with_own};
use crate::{
    App,
    error::{Error, Result},
    protected,
    providers::{Provider, origin::origin, pi},
    store::{Db, Document},
};
use agents::{Protocol, pi::models::vendor};
use api::{
    accounts::Account,
    providers::{Model, resolve},
    threads::Thread,
};
use serde_json::{Value, json};

/// Who takes none: an agent, or a model of it.
pub struct Blind {
    pub name: String,
    model: Option<String>,
}

/// What a picture goes to.
pub struct To<'a> {
    /// `None` for what the agent takes by itself.
    pub model: Option<&'a str>,
    /// `None` for a folder that is still to be made.
    pub cwd: Option<&'a str>,
    /// The conversation that goes on. A new one starts anew.
    pub thread: Option<&'a Thread>,
}

/// Refuses what the agent of a conversation, as it goes on, would not take.
pub fn refuse_pictures(app: &App, db: &Db, thread: &Thread) -> Result<()> {
    let (provider, account) = (app.providers.get(&thread.provider_id)?, db.get(thread.account_id)?);
    let to = To { model: thread.model.as_deref(), cwd: Some(&thread.cwd), thread: Some(thread) };
    let Some(Blind { name, model }) = blind(app, db, &provider, &account, &to)? else { return Ok(()) };
    let mut data = json!({
        "says": "images-none", "name": name, "threadId": thread.id, "field": "images",
        "providerId": provider.id, "expected": "a prompt without images",
    });
    if let Some(model) = model {
        data["model"] = Value::from(model);
    }
    Err(Error::Because(format!("{name} takes no images: send the prompt without them"), data))
}

pub fn blind(app: &App, db: &Db, provider: &Provider, account: &Account, to: &To) -> Result<Option<Blind>> {
    if !provider.can("images") {
        return Ok(Some(Blind { name: provider.name.clone(), model: None }));
    }
    let kept = Kept::of(db, account.id)?;
    let listed = kept.catalog.as_ref().map_or(Ok(vec![]), |list| list.models.read())?;
    let is_blind = |model: &&Model| model.images == Some(false);
    let named = |id: &str| {
        let mut found = [&provider.models, &listed].into_iter().filter_map(|rows| Some(resolve(rows, id)?.0));
        found.find(is_blind)
    };
    let found = match to.model {
        _ if provider.protocol == Some(Protocol::Pi) => {
            let own = to.model.unwrap_or("default");
            on_pi(app, db, (provider, account, &kept), to, &listed)?.and_then(|on| match on {
                On::Asked => named(own),
                On::Row(row) => Some(row).filter(is_blind),
            })
        }
        model => model.and_then(named),
    };
    Ok(found.map(|model| Blind { name: model.name.clone(), model: Some(model.id.clone()) }))
}

enum On<'a> {
    /// What it was asked for, as the list has it.
    Asked,
    Row(&'a Model),
}

/// What pi will run, or `None` where only pi can tell. Its settings, those of the folder and the conversation it goes on
/// with say so before it starts.
fn on_pi<'a>(
    app: &App,
    db: &Db,
    (provider, account, kept): (&Provider, &Account, &Kept),
    to: &To,
    listed: &'a [Model],
) -> Result<Option<On<'a>>> {
    let own = provider.env(account.isolation_dir.as_deref());
    // The list is of its files as they were.
    let is_of = |cwd: &&str| {
        let probed_at = kept.catalog.as_ref().map(|list| list.probed_at);
        probed_at.is_some_and(|then| !pi::changed(&own, cwd, then)) && kept.origin == Some(origin(provider, account))
    };
    let Some(cwd) = to.cwd.filter(is_of) else { return Ok(None) };
    let Some(settings) = pi::starts_with(provider, &own, cwd) else { return Ok(None) };
    if settings.is_named || to.model.is_some_and(|model| model != "default") {
        return Ok(Some(On::Asked));
    }
    if let Some(thread) = to.thread {
        // It starts anew, with settings of its own.
        if protected::is_bound(db, thread.id)? {
            return Ok(None);
        }
        if let Some(resumed) = pi::resumed(app, account, thread) {
            let row = |pair: &agents::pi::models::Pair| {
                resolve(listed, &pair.name()).map(|(row, _)| row).filter(|row| vendor(row) == Some(&pair.provider))
            };
            let model = || row(&resumed.model);
            let on = match &resumed.router {
                // One that the list lacks can be one that this folder brings.
                Some(router) => row(router).and_then(|row| if row.routes == Some(true) { Some(row) } else { model() }),
                None => model(),
            };
            return Ok(on.map(On::Row));
        }
    }
    Ok(settings.start(listed).map(On::Row))
}

/// A list that starts with the agent's own choice, which takes no pictures when what it ran does not: for a list that was
/// read while nothing told the agent what to run.
pub fn with_blind(provider: &Provider, listed: Vec<Model>) -> Vec<Model> {
    let is_blind = listed.iter().any(|model| model.default && model.images == Some(false));
    let mut listed = with_own(provider, listed);
    if let Some(own) = listed.iter_mut().find(|model| model.id == "default").filter(|_| is_blind) {
        own.images = Some(false);
    }
    listed
}
