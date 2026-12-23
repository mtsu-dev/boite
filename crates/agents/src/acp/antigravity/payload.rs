//! What a call of Antigravity is given and gives back, without the pictures and the copies it carries, and no longer
//! than a card can show.

use serde_json::{Map, Value, json};

const COMMAND: [&str; 4] = ["CommandLine", "command_line", "commandLine", "command"];
const FOLDER: [&str; 5] = ["Cwd", "WorkingDirectory", "working_dir", "workingDir", "cwd"];
const OUTPUT: [&str; 2] = ["combinedOutput", "combined_output"];
const EXIT: [&str; 2] = ["exitCode", "exit_code"];

/// The end of a text is the part that matters.
const LONGEST: usize = 8000;
const DEEPEST: usize = 12;

/// What is left of what may be kept of a payload.
struct Room {
    values: usize,
    letters: usize,
}

fn tail(text: &str, longest: usize) -> String {
    match text.char_indices().rev().nth(longest.saturating_sub(1)) {
        Some((at, _)) if at > 0 => format!("[earlier output truncated]\n\n{}", &text[at..]),
        _ => text.into(),
    }
}

fn first(given: &Value, names: &[&str]) -> Option<String> {
    let text = |name: &&str| Some(given[*name].as_str()?.trim()).filter(|text| !text.is_empty());
    names.iter().find_map(text).map(|text| tail(text, LONGEST))
}

pub fn command(given: &Value) -> Option<String> {
    first(given, &COMMAND)
}

/// The input, where the interface finds a command and its folder by one name each.
pub fn input(given: &Value, output: &Value) -> Value {
    let mut input = clean(given);
    for (name, value) in [
        ("command", command(given).or_else(|| command(output))),
        ("cwd", first(given, &FOLDER).or_else(|| first(output, &FOLDER))),
    ] {
        if let (Some(value), true) = (value, input.is_object()) {
            input[name] = json!(value);
        }
    }
    input
}

pub fn output(given: &Value) -> String {
    let exit = EXIT.iter().find_map(|name| given[*name].as_i64());
    match (first(given, &OUTPUT), exit) {
        (Some(text), Some(exit)) => format!("{text}\n[exit {exit}]"),
        (Some(text), None) => text,
        (None, _) => match given {
            Value::String(text) => tail(text, LONGEST),
            given => clean(given).to_string(),
        },
    }
}

fn clean(given: &Value) -> Value {
    keep(given, &mut Room { values: 512, letters: 64_000 }, 0).unwrap_or_default()
}

fn keep(given: &Value, room: &mut Room, depth: usize) -> Option<Value> {
    if depth > DEEPEST || room.values == 0 {
        return None;
    }
    room.values -= 1;
    Some(match given {
        Value::String(text) => {
            let is_image = text.get(..11).is_some_and(|start| start.eq_ignore_ascii_case("data:image/"));
            if is_image || room.letters == 0 {
                return None;
            }
            let text = tail(text, LONGEST.min(room.letters));
            room.letters = room.letters.saturating_sub(text.chars().count());
            text.into()
        }
        Value::Array(list) => list.iter().filter_map(|value| keep(value, room, depth + 1)).collect(),
        Value::Object(fields) => {
            let kept = fields.iter().filter(|(name, value)| !is_spare(given, name, value));
            let kept = kept.filter_map(|(name, value)| Some((name.clone(), keep(value, room, depth + 1)?)));
            Value::Object(kept.collect::<Map<_, _>>())
        }
        other => other.clone(),
    })
}

/// A picture, or a second copy of the output.
fn is_spare(of: &Value, name: &str, value: &Value) -> bool {
    match name {
        "data" => of["type"] == "image",
        "blob" => of["type"] == "image" || of["mimeType"].as_str().is_some_and(|kind| kind.starts_with("image/")),
        "formatted_output" | "formattedOutput" => OUTPUT.iter().any(|output| of.get(output) == Some(value)),
        _ => false,
    }
}
