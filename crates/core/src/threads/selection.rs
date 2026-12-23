//! What a conversation may run on: a model that its account lists, with a level and a speed that this model has.

use crate::{
    App,
    error::{Error, Result, log},
    providers::{Provider, models},
    store::Db,
};
use agents::Protocol;
use api::{
    AccountId,
    accounts::Account,
    agent::Pick,
    providers::{Model, tier},
    threads::Thread,
};
use serde_json::{Value, json};

/// The models an account lists.
struct Offer<'a> {
    provider: &'a Provider,
    account: AccountId,
    /// Those that its agent said, then those that its own file names.
    models: Vec<Model>,
    /// Whether its agent said any yet.
    is_read: bool,
}

/// What `pick` is on this account, or why it is not possible. A model that `held` runs on already stays possible once
/// nobody lists it any more.
pub fn check(db: &Db, provider: &Provider, account: AccountId, pick: Pick, held: Option<&Thread>) -> Result<Pick> {
    let listed = models::offered(db, provider, account)?;
    let is_read = listed.is_some();
    let mut models = listed.unwrap_or_default();
    let named = provider.models.iter().filter(|named| models.iter().all(|model| model.id != named.id));
    let named = named.cloned().collect::<Vec<_>>();
    models.extend(named);
    let offer = Offer { provider, account, models, is_read };
    let Some(wanted) = &pick.model else {
        let none = |what: &Option<String>| what.is_none();
        return if none(&pick.effort) && none(&pick.speed) { Ok(pick) } else { offer.default(pick) };
    };
    let is_held = |thread: &&Thread| {
        let kept = |asked: &Option<String>, own: &Option<String>| asked.is_none() || asked == own;
        thread.account_id == account
            && thread.model.as_ref() == Some(wanted)
            && kept(&pick.effort, &thread.effort)
            && kept(&pick.speed, &thread.speed)
    };
    match offer.find(wanted) {
        Some(model) => offer.on(model, pick),
        None if held.filter(is_held).is_some() => Ok(pick),
        None => Err(offer.no_model(wanted)),
    }
}

impl Offer<'_> {
    fn find(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|model| model.id == id)
    }

    /// A level or a speed without a model is one of the model that this account starts on.
    fn default(&self, pick: Pick) -> Result<Pick> {
        match self.models.iter().find(|model| model.default).or(self.models.first()) {
            Some(model) => self.on(model, pick),
            None => Ok(pick),
        }
    }

    fn on(&self, model: &Model, pick: Pick) -> Result<Pick> {
        let levels = model.effort.iter().flat_map(|effort| &effort.levels).map(|level| &*level.id).collect::<Vec<_>>();
        // An agent of this protocol says the levels of a model only once it runs on it.
        let is_untold = self.provider.protocol == Some(Protocol::Acp) && model.effort.is_none();
        if let Some(effort) = pick.effort.as_deref().filter(|effort| !is_untold && !levels.contains(effort)) {
            let message = match &*levels {
                [] => format!("effort: {} has no level of reasoning.", model.name),
                levels => format!("effort: {} has no level {effort}. It has {}.", model.name, levels.join(", ")),
            };
            return Err(self.refusal(message, "effort", &pick, json!(levels)));
        }
        let mut speed = None;
        if let Some(asked) = &pick.speed {
            let is_it = |tier: &&api::providers::Choice| {
                tier.id == *asked || tier.id.eq_ignore_ascii_case(asked) || tier.label.eq_ignore_ascii_case(asked)
            };
            let Some(tier) = model.speeds.iter().find(is_it).or_else(|| tier(&model.speeds, asked)) else {
                let known = model.speeds.iter().map(|tier| &*tier.id).collect::<Vec<_>>();
                let message = String::from("speed: the model does not offer this speed.");
                return Err(self.refusal(message, "speed", &pick, json!(known)));
            };
            speed = Some(tier.id.clone());
        }
        Ok(Pick { speed, ..pick })
    }

    fn no_model(&self, wanted: &str) -> Error {
        let name = &self.provider.name;
        let message = if self.is_read {
            format!("model: {name} does not offer {wanted}.")
        } else {
            format!("model: {name} has not listed its models yet. Open the list of models first.")
        };
        let pick = Pick { model: Some(wanted.into()), effort: None, speed: None };
        let known = self.models.iter().map(|model| &*model.id).collect::<Vec<_>>();
        self.refusal(message, "model", &pick, json!(known))
    }

    fn refusal(&self, message: String, field: &str, pick: &Pick, expected: Value) -> Error {
        let mut data = json!({
            "field": field, "providerId": self.provider.id, "accountId": self.account, "model": pick.model,
            "expected": expected,
        });
        match field {
            "effort" => data[field] = json!(pick.effort),
            "speed" => data[field] = json!(pick.speed),
            _ => {}
        }
        Error::Because(message, data)
    }
}

/// Has an agent that never listed its models do so, for a choice that the file of its provider does not say enough of.
pub async fn learn(app: &'static App, account: AccountId, pick: &Pick) -> Result<()> {
    let Some(model) = &pick.model else { return Ok(()) };
    let unread = app.read(|view| {
        let Some(account) = view.find::<Account>(account)? else { return Ok(None) };
        let provider = app.providers.get(&account.provider_id)?;
        let says_enough = |named: &Model| {
            let says_all = pick.effort.is_none() || named.effort.is_some();
            named.id == *model && says_all && (pick.speed.is_none() || !named.speeds.is_empty())
        };
        let is_known = provider.models.iter().any(says_enough)
            || models::offered(view, &provider, account.id)?.is_some()
            || provider.runnable().is_err();
        Ok((!is_known).then_some(account))
    })?;
    let Some(account) = unread else { return Ok(()) };
    if let Err(error) = models::read(app, account, false).await {
        log!("models for a choice: {}", error.problem().message);
    }
    Ok(())
}
