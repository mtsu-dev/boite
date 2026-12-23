//! The models Claude Code lists as it starts.

use super::ULTRATHINK;
use crate::read::list;
use api::providers::{Alias, Choice, Efforts, Model};
use serde_json::Value;

const FAMILIES: [&str; 4] = ["Fable", "Haiku", "Opus", "Sonnet"];

/// The first version of each family that Claude Code starts at `medium`. Those before start at `high`.
const MEDIUM_SINCE: [(&str, (u32, u32)); 4] =
    [("fable", (5, 2)), ("haiku", (5, 5)), ("opus", (5, 5)), ("sonnet", (5, 5))];

/// Each under its full name: the short ones mean another model with the next version.
pub fn listed(rows: &[Value]) -> Vec<Model> {
    let mut models = Vec::<Model>::new();
    for row in rows.iter().filter(|row| row["value"] != "default" && row["value"] != "auto") {
        let id = row["resolvedModel"].as_str().or(row["value"].as_str()).unwrap_or_default();
        if !id.is_empty() && models.iter().all(|model| model.id != id) {
            models.push(canonical(model(id, row)));
        }
    }
    models
}

/// A model of Claude's under its own id. It answers to `claude/<id>` too, what a gateway calls it and what an older
/// Boite kept.
pub fn canonical(mut model: Model) -> Model {
    let id = own_id(&model.id).to_string();
    if id.starts_with("claude-") && !id.contains('/') {
        let other = format!("claude/{id}");
        model.id = id;
        if model.aliases.iter().all(|alias| alias.id != other) {
            model.aliases.push(Alias { id: other, effort: None });
        }
    }
    model
}

/// `claude-opus-5-6` of `claude/claude-opus-5-6`. Any other name stays as it is.
pub fn own_id(id: &str) -> &str {
    id.strip_prefix("claude/").filter(|own| own.starts_with("claude-") && !own.contains('/')).unwrap_or(id)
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
    let default = start(id, &levels);
    Model {
        id: id.into(),
        name: if id.contains("[1m]") { format!("{name} (1M)") } else { name },
        effort: default.map(|default| Efforts { levels, default: Some(default) }),
        speeds: (row["supportsFastMode"] == true).then(|| Choice::named("fast")).into_iter().collect(),
        ..Model::default()
    }
}

/// The level a model starts on, of those it has. Claude Code does not list it: this is what its version 2.1.355 sets
/// when nothing is chosen.
pub fn start(id: &str, levels: &[Choice]) -> Option<String> {
    let id = id.to_lowercase();
    let words: Vec<_> = id.split(['-', '.', '[', '/']).collect();
    // A longer number is the date of a release.
    let number = |at: usize| words.get(at).filter(|word| word.len() < 3)?.parse::<u32>().ok();
    let is_before = |(family, since): &(&str, (u32, u32))| {
        let at = words.iter().position(|word| word == family);
        at.and_then(|at| Some((number(at + 1)?, number(at + 2).unwrap_or(0)))).is_some_and(|version| version < *since)
    };
    let wanted = if MEDIUM_SINCE.iter().any(is_before) { ["high", "medium"] } else { ["medium", "high"] };
    let level = wanted.iter().find_map(|wanted| levels.iter().find(|level| level.id == *wanted));
    level.or(levels.first()).map(|level| level.id.clone())
}

fn efforts(levels: &Value) -> Vec<Choice> {
    list(levels).filter_map(Value::as_str).map(Choice::named).collect()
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
        let other = |model: &Model| model.aliases.iter().map(|alias| alias.id.clone()).collect::<Vec<_>>();
        assert_eq!(other(&models[1]), ["claude/claude-opus-5-6[1m]"]);
        let effort = models[0].effort.as_ref().unwrap();
        let levels: Vec<_> = effort.levels.iter().map(|level| &*level.id).collect();
        assert_eq!((levels, effort.default.as_deref()), (vec!["low", "high", "ultrathink"], Some("high")));
        assert_eq!((models[0].speeds.len(), models[1].effort.is_none()), (1, true));
    }

    #[test]
    fn a_model_of_claude_has_one_id_and_its_older_name() {
        let named = |id: &str| {
            let model = canonical(canonical(Model { id: id.into(), ..Model::default() }));
            (model.id, model.aliases.into_iter().map(|alias| alias.id).collect::<Vec<_>>())
        };
        let own = ("claude-opus-5-6".to_string(), vec!["claude/claude-opus-5-6".to_string()]);
        assert_eq!([named("claude-opus-5-6"), named("claude/claude-opus-5-6")], [own.clone(), own]);
        for id in ["opus", "claude/opus", "claude/claude-x/y", "claude-x/y", "claude/"] {
            assert_eq!(named(id), (id.into(), vec![]));
        }
    }

    #[test]
    fn a_model_starts_where_claude_code_starts_it() {
        let of = |id: &str, levels: &str| {
            let levels: Vec<_> = levels.split_whitespace().map(Choice::named).collect();
            start(id, &levels).unwrap_or_default()
        };
        let medium = "claude-opus-5-6 claude-sonnet-5-6 claude-fable-5-2 claude-haiku-5-5 claude-opus-5-5 \
            claude-sonnet-5-5 claude/claude-opus-5-6 claude-opus-5-6[1m] claude-opus-5.6 claude-opus-6 \
            claude-opus-6[1m] claude-next opus";
        let high = "claude-opus-5-4 claude-opus-5 claude-opus-5[1m] claude-opus-4-20250514 claude-opus-4-1-20250805 \
            claude-sonnet-5 claude-sonnet-4-6 claude-fable-5-1 claude-fable-5 claude-haiku-4-5-20251001";
        for (ids, expected) in [(medium, "medium"), (high, "high")] {
            for id in ids.split_whitespace() {
                assert_eq!(of(id, "low medium high max"), expected, "{id}");
            }
        }
        let some = ["low high", "medium low", "low max", ""].map(|levels| of("claude-opus-5-6", levels));
        assert_eq!(some, ["high", "medium", "low", ""]);
        assert_eq!(of("claude-opus-5", "low medium"), "medium");
    }
}
