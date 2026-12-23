//! `boite desktop` where Codex Computer Use drives the programs: each command is one of its tools.

use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::desktop::{
    ComputerUse,
    computer::{Did, Image, Params, System},
};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const MACOS: &str = include_str!("macos.txt");
const WINDOWS: &str = include_str!("windows.txt");

pub fn help(system: System) -> &'static str {
    match system {
        System::Macos => MACOS,
        System::Windows => WINDOWS,
    }
}

/// How a command says an argument of its tool.
#[derive(Clone, Copy)]
enum Take {
    /// `--app`, and on Windows `--window` with it.
    Target,
    /// `@3` among the words, or `--element 3`.
    Element,
    /// An option, and the argument it is.
    Text(&'static str, &'static str),
    Number(&'static str, &'static str),
    Whole(&'static str, &'static str),
    /// `120,340`, which is two arguments.
    Point(&'static str, [&'static str; 2]),
    /// It has no value, and stands for this one.
    Switch(&'static str, &'static str, bool),
    /// Every word that is left, and what they are.
    Words(&'static str, &'static str),
}
use Take::{Element, Number, Point, Switch, Target, Text, Whole, Words};

/// The word of a command, its tool, and what it takes.
type Command = (&'static str, &'static str, &'static [Take]);

const BOTH: &[Command] = &[
    ("list-apps", "list_apps", &[]),
    (
        "click",
        "click",
        &[
            Target,
            Element,
            Number("--x", "x"),
            Number("--y", "y"),
            Text("--button", "mouse_button"),
            Whole("--count", "click_count"),
        ],
    ),
    ("type", "type_text", &[Target, Words("text", "the text to type")]),
    ("key", "press_key", &[Target, Words("key", "a key, such as Return or ctrl+s")]),
    ("set-value", "set_value", &[Target, Element, Words("value", "the value")]),
    (
        "secondary-action",
        "perform_secondary_action",
        &[Target, Element, Words("action", "the action, as the state names it")],
    ),
    ("drag", "drag", &[Target, Point("--from", ["from_x", "from_y"]), Point("--to", ["to_x", "to_y"])]),
];

const ON_MACOS: &[Command] = &[
    ("app-state", "get_app_state", &[Target]),
    (
        "select-text",
        "select_text",
        &[
            Target,
            Element,
            Words("text", "the text to select"),
            Text("--prefix", "prefix"),
            Text("--suffix", "suffix"),
            Text("--selection", "selection"),
        ],
    ),
    ("scroll", "scroll", &[Target, Element, Text("--direction", "direction"), Number("--pages", "pages")]),
];

const ON_WINDOWS: &[Command] = &[
    ("list-windows", "list_windows", &[]),
    ("window", "get_window", &[Whole("--window", "id"), Text("--app", "app")]),
    (
        "window-state",
        "get_window_state",
        &[Target, Switch("--text", "include_text", true), Switch("--no-screenshot", "include_screenshot", false)],
    ),
    ("launch", "launch_app", &[Words("app", "an app name, such as notepad")]),
    ("activate", "activate_window", &[Target]),
    (
        "scroll",
        "scroll",
        &[Target, Number("--x", "x"), Number("--y", "y"), Number("--dx", "scrollX"), Number("--dy", "scrollY")],
    ),
];

/// What to type in place of the words of `agent-desktop`, and of the other system: on macOS, then on Windows.
const INSTEAD: &[(&str, &str, &str)] = &[
    ("snapshot", "app-state --app <app>", "window-state --app <app> --window <id>"),
    (
        "screenshot",
        "app-state --app <app> (its screenshot is saved as a file)",
        "window-state --app <app> --window <id> (its screenshot is saved as a file)",
    ),
    ("find", "app-state --app <app>, then read the tree", "window-state --app <app> --window <id>, then read the tree"),
    ("wait", "app-state --app <app> again", "window-state --app <app> --window <id> again"),
    ("press", "key --app <app> <key>", "key --app <app> --window <id> <key>"),
    ("focus", "click --app <app> @N", "activate --app <app> --window <id>"),
    ("list-windows", "list-apps", "list-windows"),
    ("app-state", "app-state --app <app>", "window-state --app <app> --window <id>"),
    ("window-state", "app-state --app <app>", "window-state --app <app> --window <id>"),
    ("launch", "run <app>", "launch <app>"),
    ("activate", "click --app <app> @N", "activate --app <app> --window <id>"),
    ("window", "list-apps", "window --window <id>"),
    ("select-text", "select-text --app <app> @N \"text\"", "click --app <app> --window <id> @N, then key shift+end"),
    ("env", "run <app>", "run <program>"),
];

const VALUES: [&str; 17] = [
    "--app",
    "--window",
    "--element",
    "--x",
    "--y",
    "--button",
    "--count",
    "--direction",
    "--pages",
    "--dx",
    "--dy",
    "--from",
    "--to",
    "--json-args",
    "--prefix",
    "--suffix",
    "--selection",
];
const SWITCHES: [&str; 3] = ["--text", "--no-screenshot", "--json"];

/// What was typed after the word of a command.
#[derive(Default)]
struct Typed<'a> {
    options: HashMap<&'a str, &'a str>,
    words: Vec<&'a str>,
}

impl<'a> Typed<'a> {
    fn read(rest: &'a [String]) -> Result<Self> {
        let mut typed = Self::default();
        let mut rest = rest.iter().map(String::as_str);
        while let Some(word) = rest.next() {
            match word {
                "--" => typed.words.extend(rest.by_ref()),
                option if VALUES.contains(&option) => {
                    typed
                        .options
                        .insert(option, rest.next().with_context(|| format!("desktop: {option} needs a value"))?);
                }
                option if SWITCHES.contains(&option) => drop(typed.options.insert(option, "")),
                option if option.starts_with("--") => {
                    bail!("desktop: unknown flag {option}; boite desktop help lists them")
                }
                word => typed.words.push(word),
            }
        }
        Ok(typed)
    }

    /// Adds an argument to those of a tool, if it was typed.
    fn take(&mut self, take: Take, system: System, command: &str, given: &mut Map<String, Value>) -> Result<()> {
        let mut add = |name: &str, value| drop(given.insert(name.into(), value));
        match take {
            Target => match (self.options.get("--app"), system) {
                (Some(app), System::Macos) => add("app", json!(app)),
                (Some(app), System::Windows) => {
                    if let Some(id) = self.number("--window", true)? {
                        add("window", json!({ "app": app, "id": id }));
                    }
                }
                (None, _) => {}
            },
            Element => {
                let at = self.words.iter().position(|word| word.len() > 1 && word.starts_with('@'));
                let index = at.map(|at| &self.words.remove(at)[1..]).or(self.options.get("--element").copied());
                let Some(index) = index else { return Ok(()) };
                // Windows counts them, macOS names them.
                let number = index.parse::<u64>().ok().filter(|_| system == System::Windows);
                add("element_index", number.map_or_else(|| json!(index), |number| json!(number)));
            }
            Text(option, name) => {
                if let Some(value) = self.options.get(option) {
                    add(name, json!(value));
                }
            }
            Number(option, name) | Whole(option, name) => {
                if let Some(value) = self.number(option, matches!(take, Whole(..)))? {
                    add(name, value);
                }
            }
            Point(option, names) => {
                let Some(typed) = self.options.get(option) else { return Ok(()) };
                let both = typed.split_once(',').and_then(|(x, y)| Some([number(x, false)?, number(y, false)?]));
                let both =
                    both.with_context(|| format!("desktop: {option} expects X,Y such as 120,340, got {typed}"))?;
                names.into_iter().zip(both).for_each(|(name, value)| add(name, value));
            }
            Switch(option, name, value) => {
                if self.options.contains_key(option) {
                    add(name, json!(value));
                }
            }
            Words(name, _) if !self.words.is_empty() => add(name, json!(self.words.join(" "))),
            Words(_, what) => {
                if !self.options.contains_key("--json-args") {
                    bail!("desktop {command} needs {what}");
                }
            }
        }
        Ok(())
    }

    fn number(&self, option: &str, is_whole: bool) -> Result<Option<Value>> {
        let Some(typed) = self.options.get(option) else { return Ok(None) };
        let kind = if is_whole { "a whole number" } else { "a number" };
        let read = number(typed, is_whole).with_context(|| format!("desktop: {option} expects {kind}, got {typed}"));
        read.map(Some)
    }
}

fn number(typed: &str, is_whole: bool) -> Option<Value> {
    if let Ok(whole) = typed.parse::<i64>() {
        return Some(json!(whole));
    }
    let number = typed.parse::<f64>().ok().filter(|number| number.is_finite() && !is_whole);
    number.map(|number| json!(number))
}

/// The tool that a command is, with its arguments.
fn tool(system: System, words: &[String]) -> Result<(&'static str, Map<String, Value>)> {
    let command = words.first().map_or("", String::as_str);
    let own = if system == System::Macos { ON_MACOS } else { ON_WINDOWS };
    let Some((_, tool, takes)) = BOTH.iter().chain(own).find(|(word, ..)| *word == command) else {
        let instead = INSTEAD.iter().find(|(word, ..)| *word == command);
        let instead = instead.map(|(_, macos, windows)| if system == System::Macos { macos } else { windows });
        let instead = instead.map(|instead| format!(": use boite desktop {instead}")).unwrap_or_default();
        bail!(
            "desktop {command} is not a Codex Computer Use command on {system}{instead}; boite desktop help lists them"
        );
    };
    let mut typed = Typed::read(&words[1..])?;
    let mut given = Map::new();
    for take in *takes {
        typed.take(*take, system, command, &mut given)?;
    }
    if let Some(all) = typed.options.get("--json-args") {
        let Ok(Value::Object(all)) = serde_json::from_str(all) else {
            bail!("desktop: --json-args expects a JSON object, such as '{{\"app\": \"TextEdit\"}}'");
        };
        given.extend(all);
    }
    Ok((tool, given))
}

pub async fn act(boite: &Boite, system: System, words: &[String]) -> Result<Said> {
    let (tool, arguments) = tool(system, words)?;
    let params = Params { thread_id: boite.thread()?, tool: tool.into(), arguments };
    let did = boite.call::<ComputerUse>(params).await?;
    let mut said = Said::new(lines(&did), &did)?;
    if words.iter().take_while(|word| *word != "--").any(|word| word == "--json") {
        said.output = format!("{}\n", said.value);
    } else if did.is_error {
        let why = if said.output.is_empty() { format!("{tool} failed\n") } else { String::new() };
        (said.errors, said.output) = (said.output + &why, String::new());
    }
    Ok(if did.is_error { said.failed() } else { said })
}

/// What it said, then where its pictures are.
fn lines(Did { text, images, approvals, .. }: &Did) -> Vec<String> {
    let text = Some(text.clone()).filter(|text| !text.is_empty());
    let images = images.iter().map(|Image { path, .. }| format!("image: {}", path.display()));
    let asked = (*approvals > 0).then(|| format!("approvals asked: {approvals}"));
    text.into_iter().chain(images).chain(asked).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(system: System, words: &[&str]) -> Result<(&'static str, Value)> {
        let words: Vec<_> = words.iter().map(|word| (*word).to_string()).collect();
        tool(system, &words).map(|(tool, given)| (tool, Value::Object(given)))
    }

    #[test]
    fn each_command_is_a_tool_of_its_system() {
        use System::{Macos, Windows};
        let window = json!({ "app": "Notepad", "id": 7 });
        let cases: [(System, &[&str], &str, Value); 14] = [
            (Macos, &["list-apps"], "list_apps", json!({})),
            (Macos, &["app-state", "--app", "TextEdit"], "get_app_state", json!({ "app": "TextEdit" })),
            (
                Macos,
                &["click", "--app", "A", "@12", "--count", "2"],
                "click",
                json!({ "app": "A", "element_index": "12", "click_count": 2 }),
            ),
            (Macos, &["type", "--app", "A", "two", "words"], "type_text", json!({ "app": "A", "text": "two words" })),
            (Macos, &["type", "--app", "A", "--", "--json"], "type_text", json!({ "app": "A", "text": "--json" })),
            (
                Macos,
                &["scroll", "--app", "A", "@1", "--direction", "down", "--pages", "0.5"],
                "scroll",
                json!({ "app": "A", "element_index": "1", "direction": "down", "pages": 0.5 }),
            ),
            (
                Macos,
                &["drag", "--app", "A", "--from", "1,2.5", "--to", "-3,4"],
                "drag",
                json!({ "app": "A", "from_x": 1, "from_y": 2.5, "to_x": -3, "to_y": 4 }),
            ),
            (
                Macos,
                &["select-text", "--app", "A", "@3", "hey", "--selection", "cursor_after"],
                "select_text",
                json!({ "app": "A", "element_index": "3", "text": "hey", "selection": "cursor_after" }),
            ),
            (
                Windows,
                &["click", "--app", "Notepad", "--window", "7", "--element", "3", "--button", "right"],
                "click",
                json!({ "window": window, "element_index": 3, "mouse_button": "right" }),
            ),
            (Windows, &["window", "--window", "7"], "get_window", json!({ "id": 7 })),
            (
                Windows,
                &["window-state", "--app", "Notepad", "--window", "7", "--text", "--no-screenshot"],
                "get_window_state",
                json!({ "window": window, "include_text": true, "include_screenshot": false }),
            ),
            (
                Windows,
                &["scroll", "--app", "Notepad", "--window", "7", "--x", "1", "--y", "2", "--dx", "0", "--dy", "-120"],
                "scroll",
                json!({ "window": window, "x": 1, "y": 2, "scrollX": 0, "scrollY": -120 }),
            ),
            (Windows, &["launch", "notepad"], "launch_app", json!({ "app": "notepad" })),
            (Windows, &["key", "--json-args", r#"{"key":"Enter"}"#], "press_key", json!({ "key": "Enter" })),
        ];
        for (system, words, tool, given) in cases {
            assert_eq!(read(system, words).unwrap(), (tool, given), "{words:?}");
        }
    }

    #[test]
    fn what_it_does_not_take_names_what_to_type() {
        use System::{Macos, Windows};
        let cases: [(System, &[&str], &str); 9] = [
            (
                Macos,
                &["snapshot", "-i"],
                "desktop snapshot is not a Codex Computer Use command on macOS: use boite desktop app-state --app <app>; boite desktop help lists them",
            ),
            (Windows, &["select-text"], "use boite desktop click --app <app> --window <id> @N, then key shift+end"),
            (Windows, &["dance"], "desktop dance is not a Codex Computer Use command on Windows; boite desktop help"),
            (Macos, &["type", "--app", "A"], "desktop type needs the text to type"),
            (Macos, &["click", "--fast"], "desktop: unknown flag --fast; boite desktop help lists them"),
            (Macos, &["click", "--app"], "desktop: --app needs a value"),
            (Windows, &["window", "--window", "7.5"], "desktop: --window expects a whole number, got 7.5"),
            (Macos, &["drag", "--from", "here"], "desktop: --from expects X,Y such as 120,340, got here"),
            (Macos, &["click", "--json-args", "[1]"], "desktop: --json-args expects a JSON object"),
        ];
        for (system, words, expected) in cases {
            let said = read(system, words).unwrap_err().to_string();
            assert!(said.contains(expected), "{said}");
        }
    }
}
