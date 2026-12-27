//! How the person worked, and what they were asked or told already.

use super::Old;
use crate::{habits::Control, welcome::TOUR};
use api::push::Kind;
use serde::Deserialize;
use serde_json::{Value, json};

/// The buttons, by the names the app had for them.
const BUTTONS: [(&str, Control); 13] = [
    ("header.terminal", Control::Terminal),
    ("header.context", Control::Context),
    ("composer.worktree", Control::Worktree),
    ("sidebar.limits", Control::Limits),
    ("sidebar.add-project", Control::AddProject),
    ("panel.agents", Control::Agents),
    ("panel.messages", Control::Messages),
    ("panel.agent-browser", Control::Browser),
    ("panel.changes", Control::Changes),
    ("panel.files", Control::Files),
    ("panel.tasks", Control::Tasks),
    ("panel.trace", Control::Trace),
    ("panel.incidents", Control::Incidents),
];
const EXPERIMENTS: [(&str, &str); 4] = [
    ("project-categories", "categories"),
    ("session-import", "sessionImport"),
    ("draft-backdrop", "draftBackdrop"),
    ("design", "design"),
];

pub(super) fn take(old: &mut Old) {
    work(old);
    experiments(old);
    talk(old);
    notices(old);
    seen(old);
}

fn work(old: &mut Old) {
    let mode = old.json("boite.composer")["permissionMode"].take();
    old.put(&["mode"], mode);
    let work = old.json("boite.work");
    old.put(&["habits", "settled"], true);
    for (name, key) in [("profile", "profile"), ("start", "startIn"), ("panel", "panel")] {
        if work[key].is_string() {
            old.put(&["habits", name], work[key].clone());
        }
    }
    if work.is_object() {
        old.put(&["habits", "hidden"], json!(hidden(&work)));
    }
}

/// Before there was a list of them, one switch or the profile said it.
fn hidden(work: &Value) -> Vec<Control> {
    let Some(names) = work["hidden"].as_array() else {
        let all = work["developer"].as_bool().unwrap_or(work["profile"] != "everyday");
        return if all { Vec::new() } else { vec![Control::Terminal, Control::Trace] };
    };
    BUTTONS.iter().filter(|(name, _)| names.iter().any(|one| one == name)).map(|(_, control)| *control).collect()
}

fn experiments(old: &mut Old) {
    let on = old.json("boite.experiments");
    let has = |name: &str| on.as_array().is_some_and(|on| on.iter().any(|one| one == name));
    let mut names: Vec<_> = EXPERIMENTS.iter().filter(|(name, _)| has(name)).map(|(_, name)| *name).collect();
    // It was one before it was a switch of its own.
    if old.json("boite.features")["whip"].as_bool().unwrap_or(has("whip")) {
        names.push("whip");
    }
    old.put(&["experiments"], json!(names));
}

/// How a message is written, spoken and sent.
fn talk(old: &mut Old) {
    let chat = old.json("boite.chatActivity");
    old.put(&["spelling", "on"], chat["typingCorrection"] != false);
    if chat["coldResume"].is_string() {
        old.put(&["cold"], chat["coldResume"].clone());
    }
    let voice = old.json("boite.voice")["enabled"] != false;
    old.put(&["voice", "enabled"], voice);
    let ways = old.json("boite.diffView");
    for (name, key) in [("split", "split"), ("wrap", "wrap"), ("ignore", "ignoreWhitespace")] {
        if ways[key].is_boolean() {
            old.put(&["panel", "ways", name], ways[key].clone());
        }
    }
}

fn notices(old: &mut Old) {
    let on = old.text("boite.notifications") != Some("off");
    let muted = old.json("boite.notifications.muted");
    let kinds = muted.as_array().into_iter().flatten().filter_map(|kind| Kind::deserialize(kind).ok());
    let kinds: Vec<_> = kinds.collect();
    old.put(&["notices", "on"], on);
    old.put(&["notices", "muted"], json!(kinds));
    for (key, name) in [("boite.presence.projects", "projects"), ("boite.presence.whips", "whips")] {
        if old.text(key) == Some("1") {
            old.put(&["presence", name], true);
        }
    }
}

/// Who was shown around is not a second time, nor asked again what they answered.
fn seen(old: &mut Old) {
    if old.json("boite.onboarding")["version"].is_number() {
        old.put(&["toured"], TOUR);
    }
    if old.text("boite.telemetryAsk").is_some() {
        old.put(&["hushed"], true);
    }
}
