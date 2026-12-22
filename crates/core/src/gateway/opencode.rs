//! OpenCode takes the gateway as one more provider of models, beside its own.
//!
//! It knows only the models that its configuration names, with the levels of effort of each. A speed is another model
//! there, a twin that asks for the same one with a tier.

use super::{Gateway, KEY_VARIABLE, Way, models::Offer};
use crate::{disk::write_whole, error::Result, token};
use agents::{Env, Session};
use serde_json::{Map, Value, json};
use std::{env, path::Path};

const INLINE: &str = "OPENCODE_CONFIG_CONTENT";
const FILE: &str = "OPENCODE_CONFIG";
/// Nobody reads this one. An agent whose variables are others starts again, and here it has new models.
const MODELS: &str = "BOITE_SUBSCRIPTION_PROXY_MODELS";

/// The levels that the first version gives a model that thinks, whether it has them or not.
const INVENTED: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

impl Gateway {
    /// Adds itself to the configuration that OpenCode starts with.
    pub(super) fn configure(
        &self,
        folder: &Path,
        offers: Option<Vec<Offer>>,
        session: &mut Session,
        env: &mut Env,
    ) -> Result<()> {
        let second = self.way == Way::OpenCode2;
        let (id, providers) = (self.id(), if second { "providers" } else { "provider" });
        let offers = offers.unwrap_or_else(|| self.guess(session));
        if let (Some(model), Some(speed)) = (&session.model, &session.speed) {
            let twin = format!("{model}@{speed}");
            if offers.iter().any(|offer| self.twins(offer).contains(&twin)) {
                session.model = Some(twin);
            }
        }
        let models: Map<_, _> = offers.iter().flat_map(|offer| entries(offer, second)).collect();
        let models = json!({ providers: { id: { "models": models } } });
        let mut block = if second {
            json!({ "package": "@opencode/ai/providers/openai-compatible", "name": self.name(),
                "settings": { "baseURL": self.api }, "env": [KEY_VARIABLE] })
        } else {
            json!({ "npm": "@ai-sdk/openai-compatible", "name": self.name(),
                "options": { "baseURL": self.api, "apiKey": format!("{{env:{KEY_VARIABLE}}}") } })
        };
        let set =
            |env: &Env, name| env.iter().rev().find(|(known, _)| known == name).and_then(|(_, value)| value.clone());
        // A system starts no program with a variable as long as a few hundred models: they are in a file, which
        // OpenCode adds to the rest. A person can already have a file of their own there.
        if set(env, FILE).is_some() || env::var_os(FILE).is_some() {
            block["models"] = models[providers][id]["models"].clone();
        } else {
            let file = folder.join(if second { "opencode-v2.json" } else { "opencode.json" });
            let text = models.to_string();
            write_whole(&file, &text)?;
            env.push((MODELS.into(), Some(token::hash(text))));
            env.push((FILE.into(), Some(file.to_string_lossy().into_owned())));
        }
        let mut config: Value = set(env, INLINE).and_then(|own| serde_json::from_str(&own).ok()).unwrap_or(json!({}));
        config[providers][id] = block;
        env.push((INLINE.into(), Some(config.to_string())));
        Ok(())
    }

    /// The one that is asked for, when the gateway was not asked for its list yet.
    fn guess(&self, session: &Session) -> Vec<Offer> {
        let model = session.model.as_deref().and_then(|model| model.strip_prefix(self.id())?.strip_prefix('/'));
        model.map(Offer::named).into_iter().collect()
    }

    /// The names OpenCode has for a model at each of its speeds.
    pub(super) fn twins(&self, offer: &Offer) -> Vec<String> {
        offer.model.speeds.iter().map(|tier| format!("{}/{}@{}", self.id(), offer.model.id, tier.id)).collect()
    }
}

/// A model and its twins, as each version reads them.
fn entries(offer: &Offer, second: bool) -> Vec<(String, Value)> {
    let Offer { model, .. } = offer;
    let levels = model.effort.iter().flat_map(|effort| &effort.levels).map(|level| &*level.id).collect::<Vec<_>>();
    let mut entry = json!({ "name": model.name });
    match (offer.context, offer.output) {
        (None, None) => {}
        (Some(context), Some(output)) => entry["limit"] = json!({ "context": context, "output": output }),
        (Some(context), None) if second => entry["limit"] = json!({ "context": context }),
        (None, Some(output)) if second => entry["limit"] = json!({ "output": output }),
        _ => {}
    }
    let thinks = offer.budget || !levels.is_empty();
    // What a model takes when the gateway does not say is for OpenCode to guess.
    let is_told = !levels.is_empty() || offer.refuses_effort && !offer.budget;
    if second {
        if thinks {
            entry["compatibility"] = json!({ "reasoningField": "reasoning_content" });
        }
        if is_told {
            let variant = |id| json!({ "id": id, "settings": { "reasoningEffort": id } });
            entry["variants"] = levels.iter().map(variant).collect();
        }
    } else if thinks {
        entry["reasoning"] = json!(true);
        entry["interleaved"] = json!({ "field": "reasoning_content" });
        if is_told {
            let has = levels.iter().map(|id| (id.to_string(), json!({ "reasoningEffort": id })));
            let lacks = INVENTED.iter().filter(|id| !levels.contains(id));
            entry["variants"] = has.chain(lacks.map(|id| (id.to_string(), json!({ "disabled": true })))).collect();
        }
    }
    let twin = |tier: &api::providers::Choice| {
        let mut twin = entry.clone();
        let tiered = json!({ "service_tier": tier.id });
        if second {
            (twin["modelID"], twin["body"]) = (json!(model.id), tiered);
        } else {
            (twin["id"], twin["options"]) = (json!(model.id), tiered);
        }
        (format!("{}@{}", model.id, tier.id), twin)
    };
    let twins: Vec<_> = model.speeds.iter().map(twin).collect();
    [(model.id.clone(), entry)].into_iter().chain(twins).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::providers::{Choice, Efforts};

    #[test]
    fn a_model_is_written_as_each_version_reads_it() {
        let mut offer = Offer::named("kimi");
        assert_eq!(entries(&offer, false), [("kimi".into(), json!({ "name": "kimi" }))], "OpenCode guesses the rest");
        let levels = ["low", "high"].map(Choice::named).into();
        offer.model.effort = Some(Efforts { levels, default: None });
        offer.model.speeds = vec![Choice::named("priority")];
        (offer.context, offer.output) = (Some(9), Some(3));

        let first: Map<_, _> = entries(&offer, false).into_iter().collect();
        let (kimi, twin) = (&first["kimi"], &first["kimi@priority"]);
        assert_eq!((&kimi["limit"], &kimi["reasoning"]), (&json!({ "context": 9, "output": 3 }), &json!(true)));
        assert_eq!(
            (&kimi["variants"]["low"], &kimi["variants"]["max"]),
            (&json!({ "reasoningEffort": "low" }), &json!({ "disabled": true }))
        );
        assert_eq!((&twin["id"], &twin["options"]), (&json!("kimi"), &json!({ "service_tier": "priority" })));

        let second: Map<_, _> = entries(&offer, true).into_iter().collect();
        let levels = second["kimi"]["variants"].as_array().unwrap();
        assert_eq!(
            (levels.len(), &levels[1]),
            (2, &json!({ "id": "high", "settings": { "reasoningEffort": "high" } }))
        );
        assert_eq!(second["kimi@priority"]["modelID"], "kimi");
    }
}
