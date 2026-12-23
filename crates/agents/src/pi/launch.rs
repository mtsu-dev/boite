//! How pi is started: on which conversation and model, with what of its own, and with what Boite adds to it.

use super::args::{split, value};
use crate::{Env, Launch, Session};
use serde_json::json;
use std::path::Path;

/// Boite looks for new releases itself, and reports nothing of the person to anybody. `PI_OFFLINE` says both, but pi
/// then lists fewer models.
const OWN: [(&str, &str); 2] = [("PI_SKIP_VERSION_CHECK", "1"), ("PI_TELEMETRY", "0")];
const COMPACTION: &str = "BOITE_COMPACTION";
const RESTORE: &str = "BOITE_PI_RESTORE_EFFORT";
pub(super) const LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];
/// What an answer apart from a conversation says itself, or has nothing of.
const NOT_APART: [&str; 32] = [
    "--extension",
    "-e",
    "--skill",
    "--prompt-template",
    "--mode",
    "--model",
    "--provider",
    "--session",
    "--session-id",
    "--session-dir",
    "--fork",
    "--thinking",
    "--system-prompt",
    "--append-system-prompt",
    "--tools",
    "-t",
    "--exclude-tools",
    "-xt",
    "--no-session",
    "--continue",
    "-c",
    "--resume",
    "-r",
    "--print",
    "-p",
    "--no-tools",
    "-nt",
    "--no-builtin-tools",
    "-nbt",
    "--models",
    "--name",
    "-n",
];

/// The modules of Boite that run in pi: a file, and what it holds.
macro_rules! module {
    ($name:literal) => {
        ($name, include_str!(concat!("extensions/", $name)))
    };
}
/// Gives a conversation that goes on the effort of the person's settings, before any hook of theirs picks another.
const EFFORT: [(&str, &str); 2] = [module!("pi-effort-default.mjs"), module!("pi-effort-run.mjs")];
/// Keeps the cache of a conversation at rest alive only for a person who asked pi for that.
const WARMING: (&str, &str) = module!("pi-cache-warming.mjs");
/// Sums up the beginning of the conversation while the agent works on.
const COMPACTS: [(&str, &str); 2] = [module!("pi-compaction.mjs"), module!("pi-compaction-run.mjs")];

pub fn launch(session: &Session) -> Launch {
    let mut env: Env = OWN.map(|(name, value)| (name.into(), Some(value.into()))).to_vec();
    if session.bare {
        return Launch { program: session.program.clone(), args: apart(session), env, ..Launch::default() };
    }
    let mut args = own(session);
    let Some(folder) = &session.kept else {
        args.push("--no-session".into());
        return Launch { program: session.program.clone(), args, env, ..Launch::default() };
    };
    match session.resume.as_ref().or(session.name.as_ref()).filter(|_| !session.private) {
        Some(id) => args.extend(["--session-id", id, "--session-dir", folder].map(String::from)),
        None => args.push("--no-session".into()),
    }
    args.extend(model(session));
    // One that is held in leaves out all of that and more, and has tools of ours that `--no-tools` would take away.
    if session.protected.is_none() {
        args.extend(context(session));
    }
    let mut files = vec![];
    let mut add = |modules: &[(&str, &str)]| {
        let path = |name: &str| Path::new(&session.additions).join(name).to_string_lossy().into_owned();
        files.extend(modules.iter().map(|(name, code)| (path(name), (*code).to_string())));
        ["--extension".to_string(), path(modules[0].0)]
    };
    // The first extension that is named is the first that runs.
    let (mut before, groups) = (0, split(&args));
    for group in groups.iter().take_while(|group| !["--extension", "-e"].contains(&&*group[0])) {
        before += group.len();
    }
    args.splice(before..before, add(&EFFORT));
    if let Some(compaction) = session.compaction.as_ref().filter(|compaction| compaction.background) {
        args.extend(add(&COMPACTS));
        env.push((COMPACTION.into(), Some(compaction.told().to_string())));
    }
    args.extend(add(&[WARMING]));
    env.push((RESTORE.into(), Some(restored(&args, session.resume.is_some()))));
    Launch { program: session.program.clone(), args, env, files }
}

/// The arguments of the provider's file, but for a model when the conversation has one.
fn own(session: &Session) -> Vec<String> {
    let is_named = session.asked_model().is_some();
    let names = |group: &&[String]| group.len() == 2 && ["--provider", "--model"].contains(&&*group[0]);
    split(&session.args).into_iter().filter(|group| !(is_named && names(group))).flatten().cloned().collect()
}

/// pi reads the name of a model as a part of one. With the name of who serves it, it is that very one.
fn model(session: &Session) -> Vec<String> {
    let Some(model) = session.asked_model() else { return vec![] };
    let vendor = session.vendor.iter().flat_map(|vendor| ["--provider".into(), vendor.clone()]);
    vendor.chain(["--model".into(), model.into()]).collect()
}

/// What it leaves out of its own.
fn context(session: &Session) -> Vec<String> {
    let mode = session.context.as_ref();
    let mut args = vec![];
    match mode.and_then(|mode| mode.tools.as_deref()) {
        None => {}
        Some([]) => args.push("--no-tools".into()),
        Some(tools) => args.extend(["--tools".into(), tools.join(",")]),
    }
    if mode.is_some_and(|mode| !mode.mcp) {
        args.push("--no-mcp".into());
    }
    if mode.is_some_and(|mode| !mode.hooks) {
        args.push("--no-extensions".into());
    }
    if session.mochi || mode.is_some_and(|mode| !mode.instructions) {
        args.extend(UNTOLD.map(String::from));
    }
    args
}

/// Nothing that the person wrote for pi. The empty text stands for their `APPEND_SYSTEM.md`.
const UNTOLD: [&str; 5] = ["--no-context-files", "--no-skills", "--no-prompt-templates", "--append-system-prompt", ""];

/// One question and its answer, with nothing but the model.
fn apart(session: &Session) -> Vec<String> {
    let is_named = session.asked_model().is_some();
    let stays = |group: &&[String]| match &*group[0] {
        "--model" | "--provider" => !is_named && group.len() == 2,
        option => !NOT_APART.contains(&option),
    };
    let mut args: Vec<String> = split(&session.args).into_iter().filter(stays).flatten().cloned().collect();
    args.extend(["--mode", "rpc", "--no-tools", "--no-mcp", "--no-extensions"].map(String::from));
    args.extend(UNTOLD.map(String::from));
    args.push("--no-session".into());
    args.extend(model(session));
    if let Some(effort) = &session.effort {
        args.extend(["--thinking".into(), effort.clone()]);
    }
    args
}

/// The level that the arguments ask for, if any: pi ignores one it does not know.
fn level(args: &[String]) -> Option<&str> {
    let named = split(args).into_iter().rev().filter(|group| group.len() == 2 && group[0] == "--thinking");
    named.map(|group| &*group[1]).find(|level| LEVELS.contains(level))
}

/// What the extension of the effort has to know: whether the conversation goes on, and the level its arguments name.
/// Only pi can tell whether the end of a model's name is a level.
fn restored(args: &[String], goes_on: bool) -> String {
    let level = level(args);
    let named = value(args, "--model").filter(|model| {
        model.rsplit_once(':').is_some_and(|(_, end)| LEVELS.contains(&end.trim_end())) && level.is_none()
    });
    let model = named.map(|model| {
        let has_key = value(args, "--api-key").is_some_and(|key| !key.is_empty());
        json!({ "cliModel": model, "cliProvider": value(args, "--provider"), "inlineApiKey": has_key })
    });
    json!({ "restore": goes_on, "level": level, "model": model }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Compaction;
    use serde_json::Value;

    #[test]
    fn what_boite_adds_comes_first_and_last() {
        let args = ["--mode", "rpc", "--model", "x", "--extension", "/x.mjs"].map(String::from).to_vec();
        let compaction = Some(Compaction { tokens: Some(1000), background: true, ..Compaction::default() });
        let session = Session {
            name: Some("n".into()),
            kept: Some("/kept/t".into()),
            additions: "/own".into(),
            model: Some("a/b".into()),
            args,
            compaction,
            vendor: Some("a".into()),
            ..Session::default()
        };
        let Launch { args, files, env, .. } = launch(&session);
        let expected = "--mode rpc --extension /own/pi-effort-default.mjs --extension /x.mjs --session-id n --session-dir \
                        /kept/t --provider a --model a/b --extension /own/pi-compaction.mjs --extension \
                        /own/pi-cache-warming.mjs";
        assert_eq!((args.join(" ").replace('\\', "/"), files.len()), (expected.into(), 5));
        let value =
            |name: &str| env.iter().find(|(known, _)| known == name).and_then(|(_, value)| value.clone()).unwrap();
        let read = |name: &str| serde_json::from_str::<Value>(&value(name)).unwrap();
        assert_eq!(read("BOITE_COMPACTION")["background"], true, "{env:?}");
        assert_eq!(read("BOITE_PI_RESTORE_EFFORT"), json!({ "level": null, "model": null, "restore": false }));
        // Nothing of a private conversation is kept.
        let Launch { args, .. } = launch(&Session { private: true, ..session });
        assert!(args.join(" ").contains("--no-session") && !args.join(" ").contains("--session-id"), "{args:?}");
    }
}
