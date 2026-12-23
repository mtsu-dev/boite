//! The schema of the arguments of a tool, as short as an agent that sees many of them needs it.

use serde_json::{Map, Value, json};

/// The longest schema, in bytes of JSON.
const SCHEMA: usize = 4000;

/// The start of a text, of at most so many bytes.
pub fn cut(text: &str, most: usize) -> String {
    if text.len() <= most { text.into() } else { format!("{}...", &text[..text.floor_char_boundary(most - 3)]) }
}

/// A schema that fits: as it is if it can be, else with less and less of what describes it, and at last only the
/// arguments there is room for, those that are required first.
pub fn shorten(schema: &Value) -> Value {
    let fits = |schema: &Value| schema.to_string().len() <= SCHEMA;
    let Some(fields) = schema.as_object().filter(|_| !fits(schema)) else { return schema.clone() };
    let empty = Map::new();
    let arguments = fields.get("properties").and_then(Value::as_object).unwrap_or(&empty);
    let flat = |described: usize| {
        let arguments = arguments.iter().map(|(name, argument)| (name.clone(), kind(argument, described)));
        let mut flat = json!({ "type": "object", "properties": arguments.collect::<Map<_, _>>() });
        if let Some(required) = fields.get("required") {
            flat["required"] = required.clone();
        }
        flat
    };
    let steps: [&dyn Fn() -> Value; 4] =
        [&|| describe(schema, 0, [300, 120]), &|| describe(schema, 0, [200, 0]), &|| flat(100), &|| flat(0)];
    if let Some(shorter) = steps.iter().map(|step| step()).find(fits) {
        return shorter;
    }
    let required = fields.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let required = required.collect::<Vec<_>>();
    let others = arguments.keys().map(String::as_str).filter(|name| !required.contains(name));
    let mut shorter = json!({ "type": "object", "properties": {}, "required": [] });
    for name in required.iter().copied().chain(others) {
        let mut more = shorter.clone();
        more["properties"][name] = arguments.get(name).map_or(json!({}), |argument| kind(argument, 0));
        if let Some(needed) = more["required"].as_array_mut().filter(|_| required.contains(&name)) {
            needed.push(name.into());
        }
        if !fits(&more) {
            break;
        }
        shorter = more;
    }
    shorter
}

/// A schema whose descriptions are cut: those of its arguments to the first length, those within them to the second,
/// and none is left where that is zero.
fn describe(schema: &Value, depth: usize, lengths: [usize; 2]) -> Value {
    let Some(fields) = schema.as_object() else {
        let Some(all) = schema.as_array() else { return schema.clone() };
        return all.iter().map(|one| describe(one, depth, lengths)).collect();
    };
    let most = lengths[usize::from(depth > 1)];
    let field = |(name, value): (&String, &Value)| {
        let value = match (name.as_str(), value) {
            ("examples", _) => return None,
            ("description", Value::String(_)) if most == 0 => return None,
            ("description", Value::String(text)) => cut(text, most).into(),
            ("properties", Value::Object(all)) => {
                let all = all.iter().map(|(name, one)| (name.clone(), describe(one, depth + 1, lengths)));
                Value::Object(all.collect())
            }
            _ => describe(value, depth + 1, lengths),
        };
        Some((name.clone(), value))
    };
    Value::Object(fields.iter().filter_map(field).collect())
}

/// What kind of thing an argument is, and nothing more but the beginning of its description.
fn kind(argument: &Value, described: usize) -> Value {
    let mut kind = Map::new();
    if let Some(of) = argument.get("type") {
        kind.insert("type".into(), of.clone());
    }
    if let Some(choices) = argument.get("enum").filter(|choices| choices.to_string().len() <= 200) {
        kind.insert("enum".into(), choices.clone());
    }
    if let Some(text) = argument["description"].as_str().filter(|_| described > 0) {
        kind.insert("description".into(), cut(text, described).into());
    }
    kind.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schema_gets_as_short_as_it_must() {
        let argument = |text: usize| json!({ "type": "string", "description": "x".repeat(text), "examples": ["one"] });
        let schema = |count: usize, text: usize, deep: usize| {
            let mut all = (0..count).map(|at| (format!("a{at:03}"), argument(text))).collect::<Map<_, _>>();
            all.insert("deep".into(), json!({ "type": "object", "properties": { "in": argument(deep) } }));
            json!({ "type": "object", "properties": all, "required": ["deep"] })
        };
        let length = |schema: &Value, at: &str| schema.pointer(at).map(|text| text.as_str().unwrap().len());
        let (own, inner) = ("/properties/a000/description", "/properties/deep/properties/in/description");
        for (count, text, deep, wanted) in [
            (2, 50, 50, (Some(50), Some(50))),
            (5, 2000, 2000, (Some(300), Some(120))),
            (15, 2000, 2000, (Some(200), None)),
            (25, 2000, 2000, (Some(100), None)),
            (90, 2000, 2000, (None, None)),
        ] {
            let short = shorten(&schema(count, text, deep));
            assert!(short.to_string().len() <= SCHEMA, "{count}");
            assert_eq!((length(&short, own), length(&short, inner)), wanted, "{count}");
            assert_eq!(short["properties"].as_object().unwrap().len(), count + 1);
        }
        let short = shorten(&schema(900, 10, 10));
        assert!(short["properties"]["deep"].is_object() && short.to_string().len() <= SCHEMA);
        assert_eq!(short["required"], json!(["deep"]));
    }
}
