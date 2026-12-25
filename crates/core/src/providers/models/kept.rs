//! What Boite keeps of the models of an account.

use crate::{
    error::Result,
    providers::Provider,
    store::{Document, Tx},
};
use agents::Protocol;
use api::{
    AccountId, Json, Time,
    accounts::Account,
    providers::{Catalog, Model},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// What is kept for an account. A list alone, as it was kept while every model of Claude Code started at `high`, is not
/// read: nothing in it tells that level from one that a gateway named.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub catalog: Option<Catalog>,
    /// What the agent itself listed last, where a gateway adds to it.
    pub own: Vec<Model>,
    /// What the list was read [from](crate::providers::origin).
    pub origin: Option<String>,
    /// What Claude Code said of the models it no longer lists, each as it was started on it.
    pub held: Vec<Model>,
    /// What the codec of its agent keeps of what the agent offers.
    pub offers: Value,
    /// The models whose levels its agent was asked for since it was asked for the list: what it says none for has none.
    pub asked: BTreeSet<String>,
}

impl Kept {
    /// A list with the held ones: at the end as older ones, or for what the list does not say of them.
    pub fn with_held(&self, mut listed: Vec<Model>) -> Vec<Model> {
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
    pub fn with_efforts(&self, provider: &Provider, mut listed: Vec<Model>) -> Result<Vec<Model>> {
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

    /// Whether a model may have levels that its agent did not say yet, as it only says those of the model it is on.
    pub fn may_have(&self, provider: &Provider, model: &Model) -> bool {
        provider.protocol == Some(Protocol::Acp) && model.effort.is_none() && !self.asked.contains(&model.id)
    }

    /// Whether the list has a model with its levels, or Claude Code said that it has none.
    pub fn knows(&self, model: &str) -> Result<bool> {
        let listed = self.catalog.as_ref().map(|list| list.models.read()).transpose()?.unwrap_or_default();
        let is_told = |known: &Model| known.id == model && known.effort.is_some();
        Ok(listed.iter().any(is_told) || self.held.iter().any(|held| held.id == model))
    }
}

impl Document for Kept {
    const NAME: &'static str = "models";
    type Id = AccountId;
}

/// What the Boite before this one had listed for an account, and when: shown until the agent said it again, which the
/// first look asks of it, as nothing tells here what the list was read from.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Before {
    account_id: AccountId,
    models: Vec<Model>,
    probed_at: Time,
    own: Option<Vec<Model>>,
}

pub fn take_over(tx: &mut Tx, lists: Vec<Before>) -> Result<()> {
    for list in lists {
        let kept = Kept::of(tx, list.account_id)?;
        if kept.catalog.is_none() && tx.find::<Account>(list.account_id)?.is_some() {
            let catalog = Some(Catalog { models: Json::new(&list.models), probed_at: list.probed_at });
            Kept { catalog, own: list.own.unwrap_or_default(), ..kept }.put(tx, list.account_id)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Kept;
    use api::providers::{Choice, Efforts, Model};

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
