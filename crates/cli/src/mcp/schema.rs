//! Whether an input is what its schema wants: of JSON Schema, what `tools.json` uses.

use anyhow::{Result, bail};
use serde_json::Value;

/// What is wrong first, and where: `to.coreId is missing`.
pub fn check(schema: &Value, value: &Value, at: &str) -> Result<()> {
    let limit = |name: &str| schema[name].as_f64();
    let length = |length: usize, least: &str, most: &str| {
        let length = length as f64;
        limit(least).is_none_or(|least| length >= least) && limit(most).is_none_or(|most| length <= most)
    };
    let is_right = match (schema["type"].as_str(), value) {
        // It takes anything.
        (None, _) => true,
        (Some("string"), Value::String(text)) => {
            // The only pattern there is: that of the name of a request.
            let is_name = |text: &str| text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte));
            length(text.encode_utf16().count(), "minLength", "maxLength")
                && (schema["pattern"].is_null() || is_name(text))
                && schema["enum"].as_array().is_none_or(|words| words.contains(value))
        }
        (Some("boolean"), Value::Bool(_)) => true,
        (Some(kind @ ("integer" | "number")), Value::Number(number)) => {
            let number = number.as_f64().unwrap_or(f64::NAN);
            (kind == "number" || number.fract() == 0.0)
                && limit("minimum").is_none_or(|least| number >= least)
                && limit("maximum").is_none_or(|most| number <= most)
        }
        (Some("array"), Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                check(&schema["items"], item, &format!("{at}.{index}"))?;
            }
            length(items.len(), "minItems", "maxItems")
        }
        (Some("object"), Value::Object(fields)) => {
            let place = |name: &str| if at.is_empty() { name.into() } else { format!("{at}.{name}") };
            for name in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if !fields.contains_key(name) {
                    bail!("{} is missing", place(name));
                }
            }
            for (name, field) in fields {
                match schema["properties"].get(name) {
                    Some(schema) => check(schema, field, &place(name))?,
                    None => bail!("{} is not one of its arguments", place(name)),
                }
            }
            true
        }
        _ => false,
    };
    if is_right { Ok(()) } else { bail!("{} is not {schema}", if at.is_empty() { "the input" } else { at }) }
}

#[cfg(test)]
mod tests {
    use super::check;
    use serde_json::json;

    #[test]
    fn what_is_wrong_is_told_with_its_place() {
        let schema = json!({ "type": "object", "properties": {
            "to": { "type": "object", "properties": { "id": { "type": "string", "minLength": 1, "maxLength": 3 } },
                "required": ["id"], "additionalProperties": false },
            "limit": { "type": "integer", "minimum": 1, "maximum": 100 },
            "tasks": { "type": "array", "maxItems": 1, "items": { "type": "string", "enum": ["a", "b"] } },
            "value": {},
        }, "required": ["to"], "additionalProperties": false });
        let of = |value| check(&schema, &value, "").map_err(|error| error.to_string());
        assert_eq!(of(json!({ "to": { "id": "abc" }, "limit": 100, "tasks": ["b"], "value": [1] })), Ok(()));
        for (value, wrong) in [
            (json!({}), "to is missing"),
            (json!({ "to": {} }), "to.id is missing"),
            (json!({ "to": { "id": "a" }, "threadId": "t" }), "threadId is not one of its arguments"),
            (json!({ "to": { "id": "abcd" } }), "to.id is not"),
            (json!({ "to": { "id": "a" }, "limit": 1.5 }), "limit is not"),
            (json!({ "to": { "id": "a" }, "limit": 101 }), "limit is not"),
            (json!({ "to": { "id": "a" }, "tasks": ["c"] }), "tasks.0 is not"),
            (json!({ "to": { "id": "a" }, "tasks": ["a", "a"] }), "tasks is not"),
            (json!([]), "the input is not"),
        ] {
            assert!(of(value.clone()).is_err_and(|told| told.starts_with(wrong)), "{value}: {wrong}");
        }
    }
}
