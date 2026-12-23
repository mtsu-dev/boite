//! The tools of Codex's computer use on each system, and what each of them takes.

use serde_json::Value;

/// The two systems that OpenAI ships it on, inside the ChatGPT app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Mac,
    Windows,
}

/// The most that the arguments of a call may weigh, as JSON.
const HEAVIEST: usize = 256 * 1024;

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Number,
    Whole,
    Bool,
    /// A window as `list_apps` or `list_windows` gave it.
    Window,
    /// The number of an element in the last state.
    Element,
    OneOf(&'static [&'static str]),
}

use Kind::*;

/// A field: its name, whether it has to be there, and what it is.
type Field = (&'static str, bool, Kind);
/// A tool: its name and its fields. A field that is not here goes to the tool as it is.
type Tool = (&'static str, &'static [Field]);

const APP: Field = ("app", true, Text);
const WINDOW: Field = ("window", true, Window);
const FROM_X: Field = ("from_x", true, Number);
const FROM_Y: Field = ("from_y", true, Number);
const TO_X: Field = ("to_x", true, Number);
const TO_Y: Field = ("to_y", true, Number);
const SHOT: Field = ("screenshotId", false, Text);

const MAC: &[Tool] = &[
    ("list_apps", &[]),
    ("get_app_state", &[APP]),
    (
        "click",
        &[
            APP,
            ("click_count", false, Whole),
            ("element_index", false, Text),
            ("mouse_button", false, OneOf(&["left", "right", "middle"])),
            ("x", false, Number),
            ("y", false, Number),
        ],
    ),
    ("perform_secondary_action", &[APP, ("element_index", true, Text), ("action", true, Text)]),
    ("set_value", &[APP, ("element_index", true, Text), ("value", true, Text)]),
    (
        "select_text",
        &[
            APP,
            ("element_index", true, Text),
            ("text", true, Text),
            ("prefix", false, Text),
            ("suffix", false, Text),
            ("selection", false, OneOf(&["text", "cursor_before", "cursor_after"])),
        ],
    ),
    (
        "scroll",
        &[
            APP,
            ("element_index", true, Text),
            ("direction", true, OneOf(&["up", "down", "left", "right"])),
            ("pages", false, Number),
        ],
    ),
    ("drag", &[APP, FROM_X, FROM_Y, TO_X, TO_Y]),
    ("press_key", &[APP, ("key", true, Text)]),
    ("type_text", &[APP, ("text", true, Text)]),
];

const WINDOWS: &[Tool] = &[
    ("list_apps", &[]),
    ("list_windows", &[]),
    ("get_window", &[("id", true, Whole), ("app", false, Text)]),
    ("launch_app", &[APP]),
    ("get_window_state", &[WINDOW, ("include_screenshot", false, Bool), ("include_text", false, Bool)]),
    (
        "click",
        &[
            WINDOW,
            ("click_count", false, Whole),
            ("element_index", false, Element),
            ("mouse_button", false, OneOf(&["left", "right", "middle", "l", "r", "m"])),
            SHOT,
            ("x", false, Number),
            ("y", false, Number),
        ],
    ),
    ("press_key", &[WINDOW, ("key", true, Text)]),
    ("type_text", &[WINDOW, ("text", true, Text)]),
    (
        "scroll",
        &[WINDOW, ("x", true, Number), ("y", true, Number), ("scrollX", true, Number), ("scrollY", true, Number), SHOT],
    ),
    ("set_value", &[WINDOW, ("element_index", true, Element), ("value", true, Text)]),
    ("drag", &[WINDOW, FROM_X, FROM_Y, TO_X, TO_Y, SHOT]),
    ("perform_secondary_action", &[WINDOW, ("element_index", true, Element), ("action", true, Text)]),
    ("activate_window", &[WINDOW]),
];

fn all(on: System) -> &'static [Tool] {
    match on {
        System::Mac => MAC,
        System::Windows => WINDOWS,
    }
}

/// The names of the tools there.
pub fn tools(on: System) -> impl Iterator<Item = &'static str> {
    all(on).iter().map(|(name, _)| *name)
}

/// What is wrong with a call, if anything, with the name of the field and what it expects.
pub fn problem(on: System, tool: &str, given: &Value) -> Option<String> {
    let Some((_, fields)) = all(on).iter().find(|(name, _)| *name == tool) else {
        let system = if on == System::Mac { "macOS" } else { "Windows" };
        let known = tools(on).collect::<Vec<_>>().join(", ");
        return Some(format!("tool: expected one of {known} (Codex Computer Use on {system})"));
    };
    if !given.is_object() {
        return Some("arguments: expected a JSON object".into());
    }
    if given.to_string().len() > HEAVIEST {
        return Some(format!("arguments: expected at most {HEAVIEST} bytes of JSON"));
    }
    for (name, is_needed, kind) in *fields {
        match given.get(name) {
            None if *is_needed => {
                return Some(format!("arguments.{name}: required by {tool}, expected {}", kind.words()));
            }
            Some(Value::String(text)) if *name == "element_index" && text.is_empty() && matches!(kind, Text) => {
                return Some("arguments.element_index: expected a non-empty text".into());
            }
            Some(value) if !kind.fits(value) => {
                return Some(format!("arguments.{name}: expected {}", kind.words()));
            }
            _ => {}
        }
    }
    let has = |name| given.get(name).is_some();
    let aims = tool != "click" || has("element_index") || has("x") && has("y");
    (!aims).then(|| "arguments: click needs element_index, or both x and y".into())
}

impl Kind {
    fn words(self) -> String {
        match self {
            Text => "a text".into(),
            Number => "a number".into(),
            Whole => "a whole number".into(),
            Bool => "true or false".into(),
            Window => {
                "a window object from list_apps or list_windows, with app (a text) and id (a whole number)".into()
            }
            Element => "an element index from the last state, a whole number or a text".into(),
            OneOf(names) => format!("one of {}", names.join(", ")),
        }
    }

    fn fits(self, value: &Value) -> bool {
        let is_text = |value: &Value| value.as_str().is_some_and(|text| !text.is_empty());
        match self {
            Text => value.is_string(),
            Number => value.is_number(),
            Whole => is_whole(value),
            Bool => value.is_boolean(),
            Window => {
                let title = &value["title"];
                is_text(&value["app"]) && is_whole(&value["id"]) && (title.is_null() || title.is_string())
            }
            Element => value.as_u64().is_some() || is_text(value),
            OneOf(names) => value.as_str().is_some_and(|name| names.contains(&name)),
        }
    }
}

/// `7.0` is one, for JavaScript writes it so.
fn is_whole(value: &Value) -> bool {
    value.is_i64() || value.is_u64() || value.as_f64().is_some_and(|number| number.fract() == 0.0)
}

#[cfg(test)]
mod tests {
    use super::{System::*, *};
    use serde_json::json;

    #[test]
    fn a_call_that_no_tool_takes_is_told_what_is_wrong() {
        let on_app = |more: Value| {
            let mut given = json!({ "app": "TextEdit" });
            given.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            given
        };
        let window = json!({ "window": { "app": "notepad", "id": 7 } });
        for (on, tool, given) in [
            (Mac, "list_apps", json!({})),
            (Mac, "click", on_app(json!({ "element_index": "3" }))),
            (Mac, "click", on_app(json!({ "x": 1, "y": 2.5, "click_count": 2.0, "more": [] }))),
            (Windows, "get_window_state", window.clone()),
            (Windows, "set_value", json!({ "window": window["window"], "element_index": 4, "value": "" })),
        ] {
            assert_eq!(problem(on, tool, &given), None, "{tool} {given}");
        }
        let no_element = "arguments.element_index: expected a non-empty text";
        for (on, tool, given, what) in [
            (Mac, "launch_app", json!({}), "tool: expected one of list_apps, get_app_state"),
            (Mac, "get_app_state", json!({}), "arguments.app: required by get_app_state, expected a text"),
            (Mac, "get_app_state", json!([]), "arguments: expected a JSON object"),
            (Mac, "click", on_app(json!({ "x": 1 })), "arguments: click needs element_index, or both x and y"),
            (Mac, "click", on_app(json!({ "element_index": "" })), no_element),
            (Mac, "set_value", on_app(json!({ "element_index": "" })), no_element),
            (
                Mac,
                "scroll",
                on_app(json!({ "element_index": "3", "direction": "sideways" })),
                "arguments.direction: expected one of up, down, left, right",
            ),
            (Windows, "get_window_state", json!({ "window": { "app": "notepad" } }), "arguments.window: expected a w"),
            (Mac, "type_text", on_app(json!({ "text": "a".repeat(HEAVIEST) })), "arguments: expected at most 262144"),
        ] {
            let said = problem(on, tool, &given).unwrap_or_default();
            assert!(said.starts_with(what), "{tool}: {said}");
        }
        assert!(problem(Windows, "select_text", &json!({})).unwrap().ends_with("(Codex Computer Use on Windows)"));
    }
}
