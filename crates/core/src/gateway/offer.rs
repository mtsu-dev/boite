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
        let scale = [&says["effort"]["levels"], &thinking["levels"]].into_iter().find(|scale| scale.is_array());
        let mut levels = scale.map_or_else(|| marked.clone(), choices);
        let refuses_effort =
            says["effort"] == false || (scale.is_some() || row["reasoning_efforts"].is_array()) && levels.is_empty();
        if says["adaptive_thinking"] == true {
            // Claude Code has it as a word in the prompt.
            levels.push((Choice::named("ultrathink"), false));
        }
        let told = says["effort"]["default"].as_str().map(String::from);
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
                ..Model::default()
            },
            endpoints: serde_json::from_value(row["supported_endpoint_types"].clone()).ok(),
            budget: some(&thinking["min"]).or(some(&thinking["max"])).is_some() || thinking["dynamic_allowed"] == true,
            refuses_effort,
            context: some(&row["context_length"]).or(some(&row["context_window"])),
            output: some(&row["max_output_tokens"]),
        })
    }
}

/// Levels or tiers, each by its name alone or with more, and whether it is the one to start with.
fn choices(list: &Value) -> Vec<(Choice, bool)> {
    let mut choices = Vec::<(Choice, bool)>::new();
    for entry in list.as_array().into_iter().flatten() {
        let id = ["id", "effort"].iter().find_map(|name| entry[name].as_str()).or(entry.as_str()).unwrap_or_default();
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

/// The tiers that are faster than the usual one. `fast` is what older lists call `priority`.
fn speeds(row: &Value) -> Vec<Choice> {
    let mut speeds = Vec::<Choice>::new();
    for list in [&row["capabilities"]["speed"]["options"], &row["service_tiers"]] {
        for (tier, _) in choices(list) {
            if !matches!(&*tier.id, "default" | "standard") && speeds.iter().all(|known| known.id != tier.id) {
                speeds.push(tier);
            }
        }
    }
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
        ];
        for (mut row, levels, default, tiers, refuses) in cases {
            row["id"] = json!("a");
            let offer = Offer::of(&row).unwrap();
            let effort = offer.model.effort.unwrap_or(Efforts { levels: vec![], default: None });
            assert_eq!((&*ids(&effort.levels), effort.default.as_deref()), (levels, default), "{row}");
            assert_eq!((&*ids(&offer.model.speeds), offer.refuses_effort), (tiers, refuses), "{row}");
        }
        assert!(Offer::of(&json!({ "name": "no id" })).is_none());
    }
}
