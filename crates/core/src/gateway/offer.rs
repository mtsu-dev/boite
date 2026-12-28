//! A model as a gateway lists it. Each says the same in its own way: levels in one of three places, tiers in two.

use api::providers::{Choice, Efforts, Model};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A model, as the gateway lists it.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub model: Model,
    /// The APIs that have it, when the gateway says so.
    pub endpoints: Option<Vec<String>>,
    /// It takes a number of tokens to think with rather than a level.
    pub budget: bool,
    /// It takes no level of effort, which is not the same as nothing said of it.
    pub refuses_effort: bool,
    pub context: Option<u64>,
    pub output: Option<u64>,
}

impl Offer {
    pub fn named(id: &str) -> Self {
        Self { model: Model { id: id.into(), name: id.into(), ..Model::default() }, ..Self::default() }
    }

    /// That of one row of the list.
    pub fn of(row: &Value) -> Option<Self> {
        let id = row["id"].as_str().filter(|id| (1..=200).contains(&id.len()))?;
        let (thinking, says) = (&row["thinking"], &row["capabilities"]);
        let marked = choices(&row["reasoning_efforts"]);
        let scale = [&row["supportedReasoningEfforts"], &says["effort"]["levels"], &thinking["levels"]];
        let scale = scale.into_iter().find(|scale| scale.is_array());
        let mut levels = scale.map_or_else(|| marked.clone(), choices);
        for (level, _) in &mut levels {
            // One list has the levels it takes, and the other what each is.
            if let Some((told, _)) = marked.iter().find(|(told, _)| told.id == level.id) {
                let description = told.description.clone().or(level.description.take());
                *level = Choice { description, ..told.clone() };
            }
        }
        let refuses_effort =
            says["effort"] == false || (scale.is_some() || row["reasoning_efforts"].is_array()) && levels.is_empty();
        if says["adaptive_thinking"] == true {
            // Claude Code has it as a word in the prompt.
            levels.push((Choice::named("ultrathink"), false));
        }
        let told = first(row, ["defaultReasoningEffort", "default_reasoning_effort"]).as_str();
        let told = told.or(says["effort"]["default"].as_str()).map(String::from);
        let told =
            told.or_else(|| marked.iter().find(|(_, is_default)| *is_default).map(|(level, _)| level.id.clone()));
        let levels: Vec<_> = levels.into_iter().map(|(level, _)| level).collect();
        let known = |id: &String| levels.iter().any(|level| level.id == *id);
        let default = told.filter(known);
        let some = |value: &Value| value.as_u64().filter(|tokens| *tokens > 0);
        Some(Self {
            model: Model {
                id: id.into(),
                name: row["name"]
                    .as_str()
                    .or(row["display_name"].as_str())
                    .filter(|name| !name.is_empty())
                    .unwrap_or(id)
                    .into(),
                effort: (!levels.is_empty()).then_some(Efforts { levels, default }),
                speeds: speeds(row),
                media: media(row),
                sources: sources(row),
                ..Model::default()
            },
            endpoints: api::from_value(&row["supported_endpoint_types"]).ok(),
            budget: some(&thinking["min"]).or(some(&thinking["max"])).is_some() || thinking["dynamic_allowed"] == true,
            refuses_effort,
            context: some(&row["context_length"]).or(some(&row["context_window"])),
            output: some(&row["max_output_tokens"]),
        })
    }
}

/// What a row has under the first of its names, for a list can write them as Codex does.
fn first<'a>(row: &'a Value, names: [&str; 2]) -> &'a Value {
    names.into_iter().map(|name| &row[name]).find(|value| !value.is_null()).unwrap_or(&Value::Null)
}

/// Levels or tiers, each by its name alone or with more, and whether it is the one to start with.
fn choices(list: &Value) -> Vec<(Choice, bool)> {
    let mut choices = Vec::<(Choice, bool)>::new();
    for entry in list.as_array().into_iter().flatten() {
        let id = ["reasoningEffort", "id", "effort", "reasoning_effort"]
            .iter()
            .find_map(|name| entry[name].as_str())
            .or(entry.as_str())
            .unwrap_or_default();
        let is_id =
            !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        if is_id && choices.iter().all(|(known, _)| known.id != id) {
            let mut choice = Choice::named(id);
            if let Some(label) = entry["label"].as_str().or(entry["name"].as_str()) {
                choice.label = label.into();
            }
            choice.description = entry["description"].as_str().map(Into::into);
            choices.push((choice, entry["default"] == true));
        }
    }
    choices
}

/// Whose models a model of the gateway itself stands for.
fn sources(row: &Value) -> Vec<String> {
    let mut pools = Vec::new();
    let ids = row["sources"].as_array().into_iter().flatten().filter_map(Value::as_str);
    for pool in ids.filter_map(|id| id.split_once('/')).map(|(pool, _)| pool.to_lowercase()) {
        if !pools.contains(&pool) {
            pools.push(pool);
        }
    }
    pools
}

/// What it hears or watches.
fn media(row: &Value) -> Vec<String> {
    let said = first(row, ["inputModalities", "input_modalities"]);
    let said: Vec<_> = said.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let has = |kind: &&str| said.iter().any(|said| said.trim().eq_ignore_ascii_case(kind));
    ["audio", "video"].into_iter().filter(has).map(Into::into).collect()
}

/// The tiers that are faster than the usual one. `fast` is what older lists call `priority`.
fn speeds(row: &Value) -> Vec<Choice> {
    let faster = |list: &Value| {
        let tiers = choices(list).into_iter().map(|(tier, _)| tier);
        tiers.filter(|tier| !matches!(&*tier.id, "default" | "standard")).collect::<Vec<_>>()
    };
    let mut named = faster(first(row, ["service_tiers", "serviceTiers"]));
    if named.is_empty() {
        // Older lists have them there alone, and newer ones both ways.
        named = faster(first(row, ["additional_speed_tiers", "additionalSpeedTiers"]));
    }
    let mut speeds = faster(&row["capabilities"]["speed"]["options"]);
    named.retain(|tier| speeds.iter().all(|known| known.id != tier.id));
    speeds.append(&mut named);
    if speeds.iter().any(|tier| tier.id == "priority") {
        speeds.retain(|tier| tier.id != "fast");
    }
    speeds
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_row_says_what_the_model_takes() {
        let ids = |choices: &[Choice]| choices.iter().map(|choice| choice.id.clone()).collect::<Vec<_>>().join(" ");
        // The row, its levels, the one it says it starts on, its speeds, and whether it refuses levels.
        let cases = [
            (json!({ "thinking": { "levels": ["low", "high"] } }), "low high", None, "", false),
            (
                json!({ "capabilities": { "effort": { "levels": ["low", "max"], "default": "max" }, "adaptive_thinking": true } }),
                "low max ultrathink",
                Some("max"),
                "",
                false,
            ),
            (
                json!({ "reasoning_efforts": [{ "id": "high" }, { "id": "low", "default": true }] }),
                "high low",
                Some("low"),
                "",
                false,
            ),
            (
                json!({ "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "xhigh" }],
                    "defaultReasoningEffort": "xhigh", "serviceTiers": [], "additionalSpeedTiers": ["fast"] }),
                "low xhigh",
                Some("xhigh"),
                "fast",
                false,
            ),
            (json!({ "thinking": { "levels": [] } }), "", None, "", true),
            (json!({ "thinking": null }), "", None, "", false),
            (
                json!({ "service_tiers": ["default", { "id": "priority", "name": "Fast" }],
                "capabilities": { "speed": { "options": [{ "id": "fast" }] } } }),
                "",
                None,
                "priority",
                false,
            ),
            (
                json!({ "service_tiers": ["default"], "additional_speed_tiers": ["standard", "fast"] }),
                "",
                None,
                "fast",
                false,
            ),
        ];
        for (mut row, levels, default, tiers, refuses) in cases {
            row["id"] = json!("a");
            let offer = Offer::of(&row).unwrap();
            let effort = offer.model.effort.unwrap_or(Efforts { levels: vec![], default: None });
            assert_eq!((&*ids(&effort.levels), effort.default.as_deref()), (levels, default), "{row}");
            assert_eq!((&*ids(&offer.model.speeds), offer.refuses_effort), (tiers, refuses), "{row}");
        }
        assert!(Offer::of(&json!({ "name": "no id" })).is_none());
        let row = json!({ "id": "a", "input_modalities": ["Video", "text", "audio", 7],
            "thinking": { "levels": ["low", "high"] },
            "reasoning_efforts": [{ "id": "high", "description": "Thinks for longer" }] });
        let Model { media, effort, .. } = Offer::of(&row).unwrap().model;
        let described: Vec<_> = effort.unwrap().levels.into_iter().map(|level| level.description).collect();
        assert_eq!((media.join(" "), described), ("audio video".into(), vec![None, Some("Thinks for longer".into())]));
    }
}
