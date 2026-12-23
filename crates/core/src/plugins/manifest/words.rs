//! The words that a manifest is made of.

use serde_json::{Value, json};

pub fn bytes(count: usize) -> String {
    format!("{count} bytes")
}

/// What is there, in a few words.
pub fn described(value: Option<&Value>) -> String {
    match value {
        None => "nothing".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Array(_)) => "an array".into(),
        Some(Value::Object(_)) => "an object".into(),
        Some(Value::String(text)) if text.chars().count() > 60 => {
            json!(format!("{}...", text.chars().take(60).collect::<String>())).to_string()
        }
        Some(text @ Value::String(_)) => text.to_string(),
        Some(Value::Bool(value)) => format!("boolean {value}"),
        Some(Value::Number(value)) => format!("number {value}"),
    }
}

/// Why something is not the address of a page that a plugin may name.
pub fn https(text: &str) -> Result<(), String> {
    let uri = text.parse::<hyper::Uri>().map_err(|_| "not a URL".to_string())?;
    match (uri.scheme_str(), uri.authority()) {
        (Some("https"), Some(place)) if place.as_str().contains('@') => Err("a URL carrying credentials".into()),
        (Some("https"), Some(place)) if place.host().is_empty() => Err("a URL with no host".into()),
        (Some("https"), Some(_)) => Ok(()),
        (Some(scheme), _) => Err(format!("a {scheme} URL")),
        _ => Err("not a URL".into()),
    }
}

pub fn is_id(text: &str) -> bool {
    text.len() <= 64
        && text.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        && !text.is_empty()
        && !text.starts_with('-')
        && !text.ends_with('-')
}

/// Words joined by hyphens.
pub fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_lowercase())
        && text
            .split('-')
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

pub fn is_version(text: &str) -> bool {
    let (numbers, rest) = match text.find(['-', '+']) {
        Some(at) => (&text[..at], Some(&text[at + 1..])),
        None => (text, None),
    };
    let numbers: Vec<_> = numbers.split('.').collect();
    numbers.len() == 3
        && numbers.iter().all(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        && rest.is_none_or(|rest| {
            !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        })
}

pub fn is_program(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Whether a path stays inside its folder.
pub fn is_inside(path: &str) -> bool {
    path.len() <= 200
        && path.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}
