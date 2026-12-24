//! The settings a manifest declares, which Boite draws and keeps for the plugin.

use super::{
    manifest::{Checked, Place},
    unfit,
};
use crate::error::{Error, Result};
use api::plugins::{Manifest, Setting, SettingKind, Values};
use serde_json::{Map, Value, json};

const MOST: usize = 30;
const LONGEST: usize = 1000;
const KINDS: [&str; 5] = ["switch", "number", "slider", "text", "select"];

/// Refuses what is no list of settings.
pub fn check(place: Place, value: &Value) -> Checked {
    let Some(all) = value.as_array().filter(|all| all.len() <= MOST) else {
        return place.refuse("settings", format!("an array of at most {MOST} settings"), Some(value));
    };
    let mut keys = vec![];
    for (index, value) in all.iter().enumerate() {
        let at = format!("settings[{index}]");
        let entry = place.object(Some(value), &at, "an object with key, type, label and default")?;
        let key = check_one(place, entry, &at)?;
        if keys.contains(&key) {
            return place.refuse(&format!("{at}.key"), "a key no other setting takes", Some(key));
        }
        keys.push(key);
    }
    Ok(())
}

fn check_one<'a>(place: Place<'a>, entry: &'a Map<String, Value>, at: &str) -> Checked<&'a Value> {
    let kind = entry.get("type").and_then(Value::as_str).filter(|kind| KINDS.contains(kind));
    let Some(kind) = kind else {
        return place.refuse(&format!("{at}.type"), format!("one of {}", KINDS.join(", ")), entry.get("type"));
    };
    let more: &[_] = match kind {
        "number" | "slider" => &["min", "max", "step"],
        "select" => &["options"],
        _ => &[],
    };
    place.keys(entry, &format!("{at}."), &[&["key", "type", "label", "description", "default"], more].concat())?;
    let is_key = |key: &&Value| {
        key.as_str().is_some_and(|key| {
            key.len() <= 40
                && key.starts_with(|c: char| c.is_ascii_alphabetic())
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    };
    let Some(key) = entry.get("key").filter(is_key) else {
        let expected = "a letter, then letters, digits and _, at most 40 characters";
        return place.refuse(&format!("{at}.key"), expected, entry.get("key"));
    };
    place.text(entry.get("label"), &format!("{at}.label"), 60)?;
    if let Some(description) = entry.get("description") {
        place.text(Some(description), &format!("{at}.description"), 200)?;
    }
    match kind {
        "number" | "slider" => check_range(place, entry, at, kind == "slider")?,
        "select" => check_options(place, entry.get("options"), at)?,
        _ => {}
    }
    if entry.get("default").is_none() {
        let expected = "a value the setting can have";
        return place.refuse(&format!("{at}.default"), expected, None);
    }
    let setting = serde_json::from_value::<Setting>(Value::Object(entry.clone()));
    let setting = setting.map_err(|error| place.refusal(at, "a setting", &error.to_string()))?;
    match problem(&setting, &setting.default) {
        Some(expected) => place.refuse(&format!("{at}.default"), expected, Some(&entry["default"])),
        None => Ok(key),
    }
}

fn check_range(place: Place, entry: &Map<String, Value>, at: &str, is_slider: bool) -> Checked {
    for field in ["min", "max", "step"] {
        let (value, is_step) = (entry.get(field), field == "step");
        if value.is_none() && (!is_slider || is_step) {
            continue;
        }
        if value.and_then(Value::as_f64).is_none_or(|number| is_step && number <= 0.0) {
            let expected = match () {
                () if is_step => "a number above 0",
                () if is_slider => "a number (a slider needs min and max)",
                () => "a number",
            };
            return place.refuse(&format!("{at}.{field}"), expected, value);
        }
    }
    let bound = |field| entry.get(field).and_then(Value::as_f64);
    match (bound("min"), bound("max")) {
        (Some(min), Some(max)) if max <= min => {
            place.refuse(&format!("{at}.max"), format!("a number above min ({min})"), entry.get("max"))
        }
        _ => Ok(()),
    }
}

fn check_options(place: Place, value: Option<&Value>, at: &str) -> Checked {
    let Some(options) = value.and_then(Value::as_array).filter(|all| (1..=MOST).contains(&all.len())) else {
        let expected = format!("an array of 1 to {MOST} objects with value and label");
        return place.refuse(&format!("{at}.options"), expected, value);
    };
    let mut seen = vec![];
    for (index, option) in options.iter().enumerate() {
        let at = format!("{at}.options[{index}]");
        let option = place.object(Some(option), &at, "an object with value and label")?;
        place.keys(option, &format!("{at}."), &["value", "label"])?;
        let value = place.text(option.get("value"), &format!("{at}.value"), 60)?.to_string();
        place.text(option.get("label"), &format!("{at}.label"), 60)?;
        if seen.contains(&value) {
            return place.refuse(&format!("{at}.value"), "a value no other option takes", Some(&json!(value)));
        }
        seen.push(value);
    }
    Ok(())
}

/// What a value has to be instead, for one the setting cannot have.
fn problem(setting: &Setting, value: &Value) -> Option<String> {
    let (is_right, expected) = match setting.kind {
        SettingKind::Switch => (value.is_boolean(), "true or false".into()),
        SettingKind::Text => (
            value
                .as_str()
                .is_some_and(|text| text.chars().count() <= LONGEST && !text.contains(|c: char| c.is_ascii_control())),
            format!("a string of at most {LONGEST} characters on one line"),
        ),
        SettingKind::Select => {
            let values: Vec<_> = setting.options.iter().flatten().map(|option| option.value.as_str()).collect();
            (value.as_str().is_some_and(|value| values.contains(&value)), format!("one of {}", values.join(", ")))
        }
        SettingKind::Number | SettingKind::Slider => {
            let Setting { min, max, step, .. } = setting;
            let from = min.map(|min| format!(" from {min}")).unwrap_or_default();
            let range = [
                Some("a number".into()),
                min.map(|min| format!("at least {min}")),
                max.map(|max| format!("at most {max}")),
                step.map(|step| format!("a multiple of {step}{from}")),
            ];
            let is_in = value.as_f64().is_some_and(|value| {
                let steps = step.map_or(0.0, |step| (value - min.unwrap_or_default()) / step);
                min.is_none_or(|min| value >= min)
                    && max.is_none_or(|max| value <= max)
                    && (steps - steps.round()).abs() < 1e-9
            });
            (is_in, crate::words::joined(range, ", "))
        }
    };
    (!is_right).then_some(expected)
}

pub fn declared(manifest: &Manifest) -> &[Setting] {
    manifest.settings.as_deref().unwrap_or_default()
}

/// Every setting: what the owner chose where the plugin still takes it, else what its author did.
pub fn values(declared: &[Setting], chosen: &Values) -> Values {
    let value = |setting: &Setting| {
        let chosen = chosen.get(&setting.key).filter(|value| problem(setting, value).is_none());
        (setting.key.clone(), chosen.unwrap_or(&setting.default).clone())
    };
    declared.iter().map(value).collect()
}

/// What is kept once `change` is made: all of it is right, or nothing changes.
pub fn changed(id: &str, declared: &[Setting], chosen: &Values, change: &Value) -> Result<Values> {
    let Some(change) = change.as_object() else {
        return Err(Error::Invalid("values must be an object of setting keys and values".into()));
    };
    for (key, value) in change {
        let Some(setting) = declared.iter().find(|setting| setting.key == *key) else {
            let keys: Vec<_> = declared.iter().map(|setting| setting.key.as_str()).collect();
            let expected = match &*keys {
                [] => format!("none: {id} declares no settings"),
                keys => format!("one of {}", keys.join(", ")),
            };
            let why = format!("{id} declares no setting {key}; expected {expected}");
            return Err(unfit(&format!("values.{key}"), &expected, why));
        };
        if let Some(expected) = problem(setting, value) {
            let why = format!("{id} setting {key} must be {expected}, got {value}");
            return Err(unfit(&format!("values.{key}"), &expected, why));
        }
    }
    let mut kept = chosen.clone();
    kept.extend(change.clone());
    let mut kept = values(declared, &kept);
    kept.retain(|key, value| declared.iter().any(|setting| setting.key == *key && setting.default != *value));
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_kept_only_where_the_plugin_takes_it() {
        let declared = json!([
            { "key": "every", "type": "slider", "label": "Every", "default": 5, "min": 1, "max": 9, "step": 2 },
            { "key": "how", "type": "select", "label": "How", "default": "a",
              "options": [{ "value": "a", "label": "A" }, { "value": "b", "label": "B" }] },
        ]);
        check(Place::repository(), &declared).unwrap();
        let declared: Vec<Setting> = serde_json::from_value(declared).unwrap();
        let change = |chosen: &Values, change: Value| changed("hello", &declared, chosen, &change);

        let kept = change(&Values::new(), json!({ "every": 7, "how": "a" })).unwrap();
        assert_eq!(Value::from(kept.clone()), json!({ "every": 7 }), "a default is not a choice");
        assert_eq!(Value::from(values(&declared, &kept)), json!({ "every": 7, "how": "a" }));
        let said = |change: Result<Values>| change.unwrap_err().problem().message;
        assert_eq!(
            said(change(&kept, json!({ "how": "b", "every": 4 }))),
            "hello setting every must be a number, at least 1, at most 9, a multiple of 2 from 1, got 4"
        );
        assert_eq!(
            said(change(&kept, json!({ "what": 1 }))),
            "hello declares no setting what; expected one of every, how"
        );
        let data = change(&kept, json!({ "how": "c" })).unwrap_err().problem().data.unwrap();
        assert_eq!(data["field"], "values.how", "{data}");
        let old = json!({ "every": 100, "gone": true });
        assert_eq!(values(&declared, old.as_object().unwrap())["every"], 5, "one from before a stricter version");
    }
}
