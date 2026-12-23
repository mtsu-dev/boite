//! The broker of Windows. Its scripts are made to be loaded by a program of OpenAI, so [ours](SCRIPT) takes its place in
//! a Bun of its own: the core loads none of them, and what they start ends with that Bun.

use super::{
    answers,
    broker::{Asks, Heard, Speaks},
    codex::shortest,
};
use host::Spec;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const SCRIPT: &str = include_str!("sky-host.mjs");

/// What the script says.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Line {
    Ready,
    #[serde(rename_all = "camelCase")]
    Approval {
        id: String,
        message: Option<String>,
        tool_title: Option<String>,
        #[serde(default)]
        tool_params: Value,
        #[serde(default)]
        persist: Value,
    },
    Done {
        id: u64,
        #[serde(default)]
        value: Value,
        error: Option<String>,
        /// The program that acts is gone, and not only unwilling.
        #[serde(default)]
        fatal: bool,
    },
}

#[derive(Default)]
pub struct Sky {
    asked: u64,
    /// The command that runs, by its number.
    tool: Option<(u64, String)>,
}

impl Sky {
    pub fn launch(folder: &Path, (bun, flags): (PathBuf, [String; 2]), parts: [&PathBuf; 3]) -> anyhow::Result<Spec> {
        let script = folder.join("sky-host.mjs");
        fs::write(&script, SCRIPT)?;
        let paths = [&script].into_iter().chain(parts).map(|path| path.to_string_lossy().into_owned());
        Ok(Spec {
            program: bun.to_string_lossy().into(),
            args: flags.into_iter().chain(paths).collect(),
            cwd: folder.to_string_lossy().into(),
            ..Spec::default()
        })
    }

    fn next(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }
}

fn say(out: &mut String, message: &Value) {
    *out += &message.to_string();
    out.push('\n');
}

impl Speaks for Sky {
    /// The script says by itself that it is ready.
    fn begin(&mut self, _out: &mut String) {}

    fn call(&mut self, out: &mut String, tool: &str, arguments: Map<String, Value>) {
        let id = self.next();
        self.tool = Some((id, tool.into()));
        say(out, &json!({ "type": "call", "id": id, "tool": tool, "arguments": arguments }));
    }

    fn rest(&mut self, out: &mut String) {
        let id = self.next();
        say(out, &json!({ "type": "rest", "id": id }));
    }

    fn answer(&mut self, out: &mut String, ask: &Value, is_allowed: bool) {
        let content = if is_allowed { shortest(&ask["persist"]) } else { Value::Null };
        say(out, &json!({ "type": "approval", "id": ask["id"], "allow": is_allowed, "content": content }));
    }

    fn hear(&mut self, _out: &mut String, line: &str) -> Result<Option<Heard>, String> {
        // What its scripts print themselves is nothing to us.
        let Ok(line) = serde_json::from_str(line) else { return Ok(None) };
        Ok(Some(match line {
            Line::Ready => Heard::Ready,
            Line::Approval { id, message, tool_title: title, tool_params: params, persist } => {
                Heard::Asks(Asks { id: json!({ "id": id, "persist": persist }), message, title, params })
            }
            Line::Done { id, value, error, fatal } => match (self.tool.take_if(|(asked, _)| *asked == id), error) {
                (_, Some(why)) if fatal => return Err(why),
                (Some(_), Some(why)) => Heard::Done(Ok(answers::refusal(&why))),
                (Some((_, tool)), None) => Heard::Done(Ok(answers::of_windows(&tool, value))),
                // It gives the mouse back in any case.
                (None, _) if id == self.asked => Heard::Rested(Ok(())),
                (None, _) => return Ok(None),
            },
        }))
    }
}
