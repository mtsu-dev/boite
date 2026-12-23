//! `boite desktop`: the desktop of a conversation, and `agent-desktop` on it, or [what](computer) takes its place.

mod aim;
mod computer;
mod shared;

use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    code,
    desktop::{
        Backend, DesktopSupport, Kind, MARK, Ran, Run, RunParams, Running, Session, Start, StartParams, Status,
        StatusAnswer, Stop, Tool,
        computer::{Acting, System},
    },
    threads::ThreadParams,
};
use serde_json::json;
use std::{
    collections::HashSet,
    env,
    io::{self, Read as _},
    path::Path,
    time::Duration,
};
use tokio::process::Command;

pub const HELP: &str = include_str!("desktop/help.txt");
/// Those of Boite. Every other one is a command of `agent-desktop`.
const OURS: [&str; 6] = ["help", "status", "start", "run", "env", "stop"];
/// What `agent-desktop` says of itself, which takes no desktop.
const GUIDES: [&str; 6] = ["skills", "version", "--help", "-h", "--version", "-V"];
/// No command of `agent-desktop` waits longer.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// The longest text it reads.
const INPUT: u64 = 128 << 10;

/// The options that every command of `boite` takes come first here: the rest is for the program it names, as typed.
pub fn sort(typed: Vec<String>) -> Vec<String> {
    if typed.first().is_none_or(|word| word != "desktop") {
        return typed;
    }
    let (mut ours, mut typed) = (vec!["desktop".to_string()], typed.into_iter().skip(1).peekable());
    while let Some(option) = typed.next_if(|word| matches!(word.as_str(), "--json" | "--thread" | "--data-dir")) {
        let value = if option == "--json" { None } else { typed.next() };
        ours.extend([option].into_iter().chain(value));
    }
    let mut its: Vec<_> = typed.collect();
    // These name no program, so it is as clear at their end.
    if its.first().is_some_and(|word| OURS.contains(&word.as_str()) && word != "run") {
        let typed = its.len();
        its.retain(|word| word != "--json");
        ours.extend((its.len() < typed).then(|| "--json".into()));
    }
    ours.into_iter().chain(["--".into()]).chain(its).collect()
}

pub async fn desktop(boite: Boite) -> Result<Said> {
    let typed = boite.args.words.clone();
    let (command, rest) = typed.split_first().map_or(("status", &[][..]), |(command, rest)| (command.as_str(), rest));
    match (command, rest) {
        ("status", []) => status(&boite).await,
        ("start", rest) => start(&boite, rest).await,
        ("run", rest) => run(&boite, rest).await,
        ("env", []) => variables(&boite).await,
        ("stop", []) => {
            let answer = boite.call::<Stop>(ThreadParams { thread_id: boite.thread()? }).await?;
            Said::new([if answer.stopped { "desktop stopped" } else { "no desktop was running" }.into()], &answer)
        }
        ("status" | "env" | "stop", [more, ..]) => bail!("desktop {command} does not take {more}"),
        _ => drive(&boite, &typed).await,
    }
}

/// The help of what drives the programs of this conversation.
pub async fn help(boite: &Boite) -> &'static str {
    let asked = async { boite.call::<Status>(ThreadParams { thread_id: boite.thread()? }).await };
    asked.await.ok().as_ref().and_then(acting).map_or(HELP, computer::help)
}

/// The system of the Codex Computer Use that drives them, when it does.
fn acting(StatusAnswer { backend, computer_use, .. }: &StatusAnswer) -> Option<System> {
    computer_use.as_ref()?.support.platform.filter(|_| *backend == Backend::CodexComputerUse)
}

async fn status(boite: &Boite) -> Result<Said> {
    let answer = boite.call::<Status>(ThreadParams { thread_id: boite.thread()? }).await?;
    let mut lines = backend(&answer);
    if acting(&answer).is_none() {
        lines.extend(refusal(&answer.support));
    }
    match &answer.session {
        Some(session) => lines.extend(told(session)),
        None => lines.push("desktop: not started".into()),
    }
    Said::new(lines, &answer)
}

fn backend(answer: &StatusAnswer) -> Vec<String> {
    let mut lines = vec!["backend: agent-desktop".to_string()];
    let Some(status) = &answer.computer_use else { return lines };
    if let Some(system) = acting(answer) {
        let version = status.support.version.as_deref().unwrap_or_default();
        lines = vec![format!("backend: Codex Computer Use ({system}, {version})")];
        lines.push(status.broker.map_or(
            "broker: starts with the first command".into(),
            |Acting { started_at, calls }| {
                let s = if calls == 1 { "" } else { "s" };
                format!("broker: running since {}, {calls} command{s}", started_at.iso())
            },
        ));
    } else if let Some(why) = &status.support.reason {
        lines.push(format!("Codex Computer Use unavailable: {why}"));
    }
    lines
}

fn refusal(DesktopSupport { support, .. }: &DesktopSupport) -> Option<String> {
    support.reason.as_ref().map(|why| format!("no virtual desktop on this machine: {why}"))
}

fn told(session: &Session) -> Vec<String> {
    let Session { kind, display, width, height, .. } = session;
    let mut lines = vec![match kind {
        Kind::X11 => format!("desktop: {display} {width}x{height}"),
        Kind::Windows => format!("desktop: hidden {display} {width}x{height}"),
        Kind::Macos => "desktop: background of the user's session (macOS)".into(),
        Kind::Session => "desktop: the user's own session (Windows, Codex Computer Use)".into(),
    }];
    lines.push(if session.apps.is_empty() { "apps: none" } else { "apps:" }.into());
    for Running { pid, exit_code, command, log, .. } in &session.apps {
        let state = exit_code.map_or("running".into(), |code| format!("exited {code}"));
        lines.push(format!("  pid {pid}  {state}  {command}\n    log: {}", log.display()));
    }
    lines
}

async fn start(boite: &Boite, rest: &[String]) -> Result<Said> {
    let (width, height) = match rest {
        [] => (None, None),
        [option, size] if option == "--size" => {
            let sides =
                size.split_once('x').and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)));
            let (width, height) = sides.context("--size takes WIDTHxHEIGHT, such as 1280x800")?;
            (Some(width), Some(height))
        }
        _ => bail!("desktop start takes --size WIDTHxHEIGHT and nothing more"),
    };
    let answer = boite.call::<Start>(StartParams { thread_id: boite.thread()?, width, height }).await?;
    Said::new(told(&answer.session), &answer)
}

async fn run(boite: &Boite, rest: &[String]) -> Result<Said> {
    let command = rest.strip_prefix(&["--".to_string()]).unwrap_or(rest).to_vec();
    if command.is_empty() {
        bail!("desktop run needs a program, such as: boite desktop run gnome-calculator");
    }
    let answer = boite.call::<Run>(RunParams { thread_id: boite.thread()?, command, cwd: env::current_dir()? }).await?;
    let Ran { app: Running { pid, command, exit_code, log, .. }, session } = &answer;
    let log = log.display();
    let lines = match exit_code {
        None => vec![format!("{command}: running as pid {pid} on {}", session.display), format!("log: {log}")],
        Some(code) => vec![format!("{command}: exited at once with code {code}; its output is in {log}")],
    };
    Said::new(lines, &answer)
}

async fn variables(boite: &Boite) -> Result<Said> {
    let mut session = opened(boite.call::<Status>(ThreadParams { thread_id: boite.thread()? }).await?, "start")?;
    if session.kind != Kind::X11 {
        bail!("only a Linux desktop is reached by its environment; start the program with boite desktop run");
    }
    // What carries it ends with the desktop, and this is for a shell of the agent.
    session.env.remove(MARK);
    let lines = session.env.iter().map(|(name, value)| match value.as_str() {
        "" => format!("unset {name}"),
        value => format!("export {name}={}", quoted(value)),
    });
    Said::new(lines, &json!({ "env": session.env }))
}

fn opened(answer: StatusAnswer, first: &str) -> Result<Session> {
    if let Some(why) = refusal(&answer.support) {
        bail!(why);
    }
    answer.session.with_context(|| format!("no desktop yet: boite desktop {first}"))
}

/// One command of `agent-desktop`, with its own output and exit code.
async fn drive(boite: &Boite, words: &[String]) -> Result<Said> {
    // After `--` comes a text, never an option.
    let options = || words.iter().take_while(|word| *word != "--");
    let is_guide = GUIDES.contains(&words[0].as_str()) || options().any(|word| word == "--help" || word == "-h");
    let asked = ThreadParams { thread_id: boite.thread()? };
    let session = if is_guide {
        None
    } else {
        let answer = boite.call::<Status>(asked).await?;
        if let Some(system) = acting(&answer) {
            return computer::act(boite, system, words).await;
        }
        Some(opened(answer, "run <app> starts one with the app")?)
    };
    shared::refuse(session.as_ref().map_or(Kind::X11, |session| session.kind), words)?;
    let tool = match boite.client.call::<Tool>(&asked).await {
        Ok(tool) => tool.path,
        // Boite could not bring its own, and the agent may have one.
        Err(problem) => {
            let own = host::locate("agent-desktop").filter(|_| problem.code == code::UNAVAILABLE);
            own.with_context(|| problem.message)?
        }
    };
    let own = session.as_ref().filter(|session| session.kind == Kind::Macos).map(own);
    if let Some(own) = &own {
        let list = ["list-windows".to_string()];
        let list = if aim::names_one(words) { said_by(&tool, &session, &list, &[]).await?.0 } else { String::new() };
        aim::refuse(words, &aim::windows(&list), own)?;
    }
    let mut input = vec![];
    if options().any(|word| word == "--stdin") {
        io::stdin().take(INPUT + 1).read_to_end(&mut input)?;
        if input.len() as u64 > INPUT {
            bail!("--stdin takes at most {INPUT} bytes");
        }
    }
    let (mut output, mut errors, code) = said_by(&tool, &session, words, &input).await?;
    if is_guide {
        (output, errors) = (in_our_words(&output), in_our_words(&errors));
    }
    if let Some(own) = own.filter(|_| ["list-apps", "list-windows"].contains(&words[0].as_str())) {
        output = aim::only_its(output, &own);
    }
    let value = json!({ "stdout": output, "stderr": errors, "exitCode": code });
    Ok(Said { output, errors, code, value })
}

/// The processes that the conversation started, and what those did.
fn own(session: &Session) -> HashSet<u32> {
    let running = session.apps.iter().filter(|app| app.exit_code.is_none()).map(|app| app.pid);
    host::desktop::below(running.collect(), &host::desktop::programs())
}

/// Runs the tool where the programs are. Its output, its errors and its code.
async fn said_by(tool: &Path, on: &Option<Session>, words: &[String], input: &[u8]) -> Result<(String, String, i32)> {
    let mut command = match on {
        Some(Session { kind: Kind::Windows, display, .. }) => {
            let mut command = Command::new(env::current_exe()?);
            command.args(["desktop-run", display]).arg(tool);
            command
        }
        _ => Command::new(tool),
    };
    command.args(words);
    for (name, value) in on.iter().flat_map(|session| &session.env) {
        if value.is_empty() {
            command.env_remove(name)
        } else {
            command.env(name, value)
        };
    }
    let done = host::run(command, input, PATIENCE).await?;
    let [output, errors] = [done.stdout, done.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
    Ok((output, errors, done.status.code().unwrap_or(1)))
}

/// The guides name the tool as if one called it by itself. Only a command is rewritten: in backquotes, in `$(..)`, at
/// the start of a line, or after `Usage:`.
fn in_our_words(text: &str) -> String {
    const NAME: &str = "agent-desktop ";
    let mut parts = text.split(NAME);
    let mut said = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let line = said.rsplit('\n').next().unwrap_or_default();
        let starts = ["`", "$(", "Usage: "].iter().any(|before| said.ends_with(before)) || line.trim().is_empty();
        let word = part.split(|letter: char| !letter.is_alphanumeric()).next().unwrap_or_default();
        let is_command = part.starts_with(|first: char| first.is_alphanumeric() || "_@<[-".contains(first));
        let ours = starts && is_command && !["mcp", "sandbox"].contains(&word);
        said += if ours { "boite desktop " } else { NAME };
        said += part;
    }
    said
}

/// As a shell reads it back.
pub fn quoted(value: &str) -> String {
    let is_plain = value.chars().all(|letter| letter.is_ascii_alphanumeric() || "_.:/=@,+-".contains(letter));
    if is_plain { value.into() } else { format!("'{}'", value.replace('\'', r"'\''")) }
}

#[cfg(test)]
mod tests {
    use super::{in_our_words, sort};

    #[test]
    fn a_word_after_the_command_is_for_the_program_it_names() {
        let sorted = |line: &str| sort(line.split(' ').map(String::from).collect()).join(" ");
        assert_eq!(sorted("desktop --json --thread t status"), "desktop --json --thread t -- status");
        assert_eq!(sorted("desktop status --json"), "desktop --json -- status");
        assert_eq!(sorted("desktop run code --json"), "desktop -- run code --json");
        assert_eq!(sorted("desktop find --json --thread x"), "desktop -- find --json --thread x");
        assert_eq!(sorted("browser open --json"), "browser open --json");
    }

    #[test]
    fn a_guide_names_the_command_an_agent_has() {
        let guide =
            "Run `agent-desktop snapshot -i`, or agent-desktop mcp.\n  agent-desktop click @e1\n`agent-desktop mcp`";
        let ours =
            "Run `boite desktop snapshot -i`, or agent-desktop mcp.\n  boite desktop click @e1\n`agent-desktop mcp`";
        assert_eq!(in_our_words(guide), ours);
    }
}
