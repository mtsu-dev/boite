//! OpenAI's Codex Computer Use, which comes with the ChatGPT app: what drives the programs of a person in place of
//! `agent-desktop`. These are its tools on each system, and what each takes.
//!
//! They were read from codex-computer-use-mcp, MIT, Copyright (c) 2026 Thomas Mustier: `THIRD_PARTY_NOTICES.md`.

use crate::{ThreadId, Time, none};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{fmt, path::PathBuf};

/// The most that a call says, as JSON.
pub const MOST: usize = 256 << 10;

/// The systems it is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum System {
    Macos,
    Windows,
}

impl fmt::Display for System {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(if *self == Self::Macos { "macOS" } else { "Windows" })
    }
}

/// Whether it is on this machine, and what stands in the way.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Support {
    pub available: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub platform: Option<System>,
    #[serde(default, skip_serializing_if = "none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    pub support: Support,
    /// What acts for the conversation. The first command starts it.
    pub broker: Option<Acting>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Acting {
    pub started_at: Time,
    /// How many commands it did.
    pub calls: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Params {
    pub thread_id: ThreadId,
    pub tool: String,
    pub arguments: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Did {
    pub tool: String,
    pub platform: System,
    /// The app or Codex refused, and `text` says why.
    pub is_error: bool,
    pub text: String,
    pub images: Vec<Image>,
    /// What it said for programs. A picture in it is only the path of its file.
    #[serde(default, skip_serializing_if = "none")]
    pub structured: Option<Value>,
    /// How many cards a person was shown.
    pub approvals: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub path: PathBuf,
    pub mime_type: String,
    pub bytes: usize,
}

/// What an argument is.
#[derive(Clone, Copy)]
enum Kind {
    Text,
    Number,
    Whole,
    Flag,
    /// As it was listed: `app`, `id`, perhaps `title`.
    Window,
    /// By its number in what was last seen of the program.
    Element,
    OneOf(&'static [&'static str]),
}
use Kind::{Element, Flag, Number, OneOf, Text, Whole, Window};

/// An argument, and whether the tool can do without.
type Argument = (&'static str, Kind, bool);
type Tool = (&'static str, &'static [Argument]);

const NEEDED: bool = true;
const FREE: bool = false;
const APP: Argument = ("app", Text, NEEDED);
const IN: Argument = ("window", Window, NEEDED);
const SEEN: Argument = ("screenshotId", Text, FREE);
const FROM_X: Argument = ("from_x", Number, NEEDED);
const FROM_Y: Argument = ("from_y", Number, NEEDED);
const TO_X: Argument = ("to_x", Number, NEEDED);
const TO_Y: Argument = ("to_y", Number, NEEDED);

const MACOS: &[Tool] = &[
    ("list_apps", &[]),
    ("get_app_state", &[APP]),
    (
        "click",
        &[
            APP,
            ("click_count", Whole, FREE),
            ("element_index", Text, FREE),
            ("mouse_button", OneOf(&["left", "right", "middle"]), FREE),
            ("x", Number, FREE),
            ("y", Number, FREE),
        ],
    ),
    ("perform_secondary_action", &[APP, ("element_index", Text, NEEDED), ("action", Text, NEEDED)]),
    ("set_value", &[APP, ("element_index", Text, NEEDED), ("value", Text, NEEDED)]),
    (
        "select_text",
        &[
            APP,
            ("element_index", Text, NEEDED),
            ("text", Text, NEEDED),
            ("prefix", Text, FREE),
            ("suffix", Text, FREE),
            ("selection", OneOf(&["text", "cursor_before", "cursor_after"]), FREE),
        ],
    ),
    (
        "scroll",
        &[
            APP,
            ("element_index", Text, NEEDED),
            ("direction", OneOf(&["up", "down", "left", "right"]), NEEDED),
            ("pages", Number, FREE),
        ],
    ),
    ("drag", &[APP, FROM_X, FROM_Y, TO_X, TO_Y]),
    ("press_key", &[APP, ("key", Text, NEEDED)]),
    ("type_text", &[APP, ("text", Text, NEEDED)]),
];

const WINDOWS: &[Tool] = &[
    ("list_apps", &[]),
    ("list_windows", &[]),
    ("get_window", &[("id", Whole, NEEDED), ("app", Text, FREE)]),
    ("launch_app", &[APP]),
    ("get_window_state", &[IN, ("include_screenshot", Flag, FREE), ("include_text", Flag, FREE)]),
    (
        "click",
        &[
            IN,
            ("click_count", Whole, FREE),
            ("element_index", Element, FREE),
            ("mouse_button", OneOf(&["left", "right", "middle", "l", "r", "m"]), FREE),
            SEEN,
            ("x", Number, FREE),
            ("y", Number, FREE),
        ],
    ),
    ("press_key", &[IN, ("key", Text, NEEDED)]),
    ("type_text", &[IN, ("text", Text, NEEDED)]),
    (
        "scroll",
        &[
            IN,
            ("x", Number, NEEDED),
            ("y", Number, NEEDED),
            ("scrollX", Number, NEEDED),
            ("scrollY", Number, NEEDED),
            SEEN,
        ],
    ),
    ("set_value", &[IN, ("element_index", Element, NEEDED), ("value", Text, NEEDED)]),
    ("drag", &[IN, FROM_X, FROM_Y, TO_X, TO_Y, SEEN]),
    ("perform_secondary_action", &[IN, ("element_index", Element, NEEDED), ("action", Text, NEEDED)]),
    ("activate_window", &[IN]),
];

impl fmt::Display for Kind {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Text => "a text",
            Number => "a number",
            Whole => "a whole number",
            Flag => "true or false",
            Window => "a window object from list_apps or list_windows, with app (a text) and id (a whole number)",
            Element => "an element index from the last state, a whole number or a text",
            OneOf(names) => return write!(out, "one of {}", names.join(", ")),
        })
    }
}

impl Kind {
    fn takes(self, value: &Value) -> bool {
        match self {
            Text => value.is_string(),
            Number => value.is_number(),
            Whole => is_whole(value),
            Flag => value.is_boolean(),
            Window => {
                let has_app = value["app"].as_str().is_some_and(|app| !app.is_empty());
                has_app && is_whole(&value["id"]) && value.get("title").is_none_or(Value::is_string)
            }
            Element => value.as_u64().is_some() || value.as_str().is_some_and(|index| !index.is_empty()),
            OneOf(names) => value.as_str().is_some_and(|value| names.contains(&value)),
        }
    }
}

fn is_whole(value: &Value) -> bool {
    value.is_i64() || value.is_u64() || value.as_f64().is_some_and(|number| number.fract() == 0.0)
}

/// What is wrong with a call, before anything acts on it. An argument that is not known here goes on as it is.
pub fn problem(system: System, tool: &str, given: &Map<String, Value>) -> Option<String> {
    let tools = if system == System::Macos { MACOS } else { WINDOWS };
    let Some((_, takes)) = tools.iter().find(|(name, _)| *name == tool) else {
        let names: Vec<_> = tools.iter().map(|(name, _)| *name).collect();
        return Some(format!("tool: expected one of {} (Codex Computer Use on {system})", names.join(", ")));
    };
    if serde_json::to_vec(given).is_ok_and(|said| said.len() > MOST) {
        return Some(format!("arguments: expected at most {MOST} bytes of JSON"));
    }
    for (name, kind, is_needed) in *takes {
        match given.get(*name) {
            None if *is_needed => return Some(format!("arguments.{name}: required by {tool}, expected {kind}")),
            Some(value) if !kind.takes(value) => return Some(format!("arguments.{name}: expected {kind}")),
            Some(Value::String(index)) if *name == "element_index" && index.is_empty() => {
                return Some("arguments.element_index: expected a non-empty text".into());
            }
            _ => {}
        }
    }
    let has = |name| given.contains_key(name);
    let aims = has("element_index") || has("x") && has("y");
    (tool == "click" && !aims).then(|| "arguments: click needs element_index, or both x and y".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn said(system: System, tool: &str, given: Value) -> String {
        let Value::Object(given) = given else { panic!("{given} is no object") };
        problem(system, tool, &given).unwrap_or_default()
    }

    #[test]
    fn what_is_wrong_with_a_call_names_the_argument_and_what_it_is() {
        use System::{Macos, Windows};
        let window = json!({ "app": "notepad", "id": 7 });
        for (system, tool, given, expected) in [
            (Macos, "list_apps", json!({}), ""),
            (Macos, "click", json!({ "app": "TextEdit", "element_index": "3" }), ""),
            (Macos, "click", json!({ "app": "TextEdit", "x": 1.5, "y": 2 }), ""),
            (Macos, "click", json!({ "app": "TextEdit", "x": 1 }), "click needs element_index, or both x and y"),
            (
                Macos,
                "click",
                json!({ "app": "TextEdit", "element_index": 3 }),
                "arguments.element_index: expected a text",
            ),
            (Macos, "set_value", json!({ "app": "A", "element_index": "", "value": "" }), "expected a non-empty text"),
            (Macos, "get_app_state", json!({}), "arguments.app: required by get_app_state, expected a text"),
            (Macos, "scroll", json!({ "app": "A", "element_index": "1", "direction": "sideways" }), "one of up, down"),
            (Macos, "list_windows", json!({}), "tool: expected one of list_apps, get_app_state"),
            (Windows, "click", json!({ "window": window, "element_index": 3 }), ""),
            (
                Windows,
                "click",
                json!({ "window": { "app": "notepad" }, "x": 1, "y": 1 }),
                "a window object from list_apps",
            ),
            (Windows, "get_window", json!({ "id": 7.5 }), "arguments.id: expected a whole number"),
            (Windows, "get_window_state", json!({ "window": window, "include_text": "yes" }), "expected true or false"),
            (Windows, "type_text", json!({ "window": window, "text": "x".repeat(MOST) }), "at most 262144 bytes"),
            (Windows, "activate_window", json!({ "window": window, "later": true }), ""),
        ] {
            let said = said(system, tool, given);
            assert!(if expected.is_empty() { said.is_empty() } else { said.contains(expected) }, "{tool}: {said}");
        }
    }
}
