//! JSON as somebody wrote it by hand: what it says, or which of its fields is wrong.

use crate::error::misread;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::iter::once;

/// What it says, or what is wrong with it: `schedule.at must be a whole number`.
pub fn read<T: DeserializeOwned>(typed: &Value) -> Result<T, String> {
    tried(typed).map_err(|(place, reason)| {
        let place = if place == "." { "" } else { &place };
        match inside::<T>(typed, place, &reason) {
            Some(name) => misread(format!("{place}.{name}").trim_start_matches('.'), &reason),
            None => misread(place, &reason),
        }
    })
}

fn tried<T: DeserializeOwned>(typed: &Value) -> Result<T, (String, String)> {
    serde_path_to_error::deserialize(typed).map_err(|error| (error.path().to_string(), error.inner().to_string()))
}

/// An object whose `kind` says what else it holds is read as a whole, so the error has only the place of the object.
/// The wrong field is the first that fails for the same reason when it stands alone beside the kind.
fn inside<'a, T: DeserializeOwned>(typed: &'a Value, place: &str, reason: &str) -> Option<&'a str> {
    let at = if place.is_empty() { String::new() } else { format!("/{}", place.replace('.', "/")) };
    let object = typed.pointer(&at)?.as_object()?;
    let fails_alike = |is_kept: &dyn Fn(&str) -> bool| {
        let mut less = typed.clone();
        if let Some(object) = less.pointer_mut(&at).and_then(Value::as_object_mut) {
            object.retain(|name, _| is_kept(name));
        }
        tried::<T>(&less).is_err_and(|(_, other)| other == reason)
    };
    // It is the object itself: none belongs there, or a field is missing, which names itself.
    if reason.starts_with("missing field") || fails_alike(&|_| false) {
        return None;
    }
    once("kind")
        .chain(object.keys().map(String::as_str))
        .find(|name| fails_alike(&|other| other == "kind" || other == *name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{browser::Action, triggers::Draft};
    use serde_json::json;

    #[test]
    fn a_wrong_field_is_named_where_it_is() {
        let good = json!({ "agentId": api::MochiId::new(), "name": "Tests", "prompt": "Look.", "enabled": true,
            "cooldownSeconds": 60, "source": { "kind": "webhook" } });
        assert!(read::<Draft>(&good).is_ok());
        let file = |field: &str, value: Value| {
            let mut source = json!({ "kind": "file", "projectId": api::ProjectId::new(), "patterns": ["*.py"],
                "debounceMs": 1000 });
            source[field] = value;
            ("source", source)
        };
        for ((field, value), said) in [
            (("name", json!(5)), "name must be a string"),
            (("name", json!({ "kind": "file" })), "name must be a string"),
            (("cooldownSeconds", json!(-1)), "cooldownSeconds must be a whole number of 0 or more"),
            (("source", Value::Null), "source must be an object"),
            (("source", json!("webhook")), "source must be an object"),
            (("source", json!({})), "source.kind: expected a value"),
            (("source", json!({ "projectId": "Tides", "kind": "folder" })), "source.kind must be one of webhook, "),
            (("source", json!({ "kind": "incidents" })), "source.projectId: expected a value"),
            (file("projectId", json!("Tides")), "source.projectId: expected an id such as prj_..., got \"Tides\""),
            (file("patterns", json!("*.py")), "source.patterns must be an array"),
            (file("debounceMs", json!("1000")), "source.debounceMs must be a whole number of 0 or more"),
        ] {
            let mut wrong = good.clone();
            wrong[field] = value;
            let heard = read::<Draft>(&wrong).unwrap_err();
            assert!(heard.starts_with(said), "{wrong}: {heard}");
        }
        let heard = read::<Action>(&json!({ "kind": "get", "what": "color" })).unwrap_err();
        assert!(heard.starts_with("what must be one of text, html, "), "{heard}");
    }
}
