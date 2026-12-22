//! The models Claude Code lists as it starts.

use super::ULTRATHINK;
use api::providers::{Choice, Efforts, Model};
use serde_json::Value;

const FAMILIES: [&str; 4] = ["Fable", "Haiku", "Opus", "Sonnet"];

/// Each under its full name: the short ones mean another model with the next version.
pub fn listed(rows: &[Value]) -> Vec<Model> {
    let mut models = Vec::<Model>::new();
    for row in rows.iter().filter(|row| row["value"] != "default" && row["value"] != "auto") {
        let id = row["resolvedModel"].as_str().or(row["value"].as_str()).unwrap_or_default();
        if !id.is_empty() && models.iter().all(|model| model.id != id) {
            models.push(model(id, row));
        }
    }
    models
}

fn model(id: &str, row: &Value) -> Model {
    let shown = row["displayName"].as_str().unwrap_or(id);
    // A bare `Opus` has its version in the description.
    let name = [shown, row["description"].as_str().unwrap_or_default()].into_iter().find_map(versioned);
    let name = name.unwrap_or_else(|| shown.trim().trim_start_matches("Claude ").into());
    let mut levels = efforts(&row["supportedEffortLevels"]);
    if row["supportsAdaptiveThinking"] == true {
        levels.push(Choice::named(ULTRATHINK));
    }
    let default = levels.iter().find(|level| level.id == "high").or(levels.first()).map(|level| level.id.clone());
    Model {
        id: id.into(),
        name: if id.contains("[1m]") { format!("{name} (1M)") } else { name },
        effort: default.map(|default| Efforts { levels, default: Some(default) }),
        speeds: (row["supportsFastMode"] == true).then(|| Choice::named("fast")).into_iter().collect(),
        ..Model::default()
    }
}

fn efforts(levels: &Value) -> Vec<Choice> {
    levels.as_array().into_iter().flatten().filter_map(Value::as_str).map(Choice::named).collect()
}

/// `Opus 5.6` of `Claude Opus 5.6 · For complex work`.
fn versioned(text: &str) -> Option<String> {
    let mut words = text.split_whitespace().skip_while(|word| *word == "Claude");
    let (family, version) = (words.next()?, words.next()?);
    let is_version = version.split('.').all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    (FAMILIES.contains(&family) && is_version).then(|| format!("{family} {version}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Rows of Claude Code 2.1.354.
    #[test]
    fn a_model_has_its_full_name_and_its_levels() {
        let rows = [
            json!({ "value": "default", "displayName": "Default (recommended)", "description": "Opus 5.6 · For complex work" }),
            json!({ "value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus",
                "description": "Opus 5.6 · For complex work", "supportedEffortLevels": ["low", "high"],
                "supportsAdaptiveThinking": true, "supportsFastMode": true }),
            json!({ "value": "opus[1m]", "resolvedModel": "claude-opus-5-6[1m]", "displayName": "Opus (1M context)",
                "description": "Opus 5.6 with 1M context" }),
            json!({ "value": "claude-opus-5-6", "displayName": "Claude Opus 5.6" }),
        ];
        let models = listed(&rows);
        let names: Vec<_> = models.iter().map(|model| (&*model.id, &*model.name)).collect();
        assert_eq!(names, [("claude-opus-5-6", "Opus 5.6"), ("claude-opus-5-6[1m]", "Opus 5.6 (1M)")]);
        let effort = models[0].effort.as_ref().unwrap();
        let levels: Vec<_> = effort.levels.iter().map(|level| &*level.id).collect();
        assert_eq!((levels, effort.default.as_deref()), (vec!["low", "high", "ultrathink"], Some("high")));
        assert_eq!((models[0].speeds.len(), models[1].effort.is_none()), (1, true));
    }
}
