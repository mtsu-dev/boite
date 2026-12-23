//! `boite desktop`: the desktop of a conversation, and `agent-desktop` on it.

mod shared;

use crate::boite::{Boite, Said};
use anyhow::{Context, Result, bail};
use api::{
    desktop::{
        DesktopSupport, Kind, MARK, Ran, Run, RunParams, Running, Session, Start, StartParams, Status, Stop, Tool,
    },
    threads::ThreadParams,
};
use serde_json::json;
use std::{
    env,
    io::{self, Read as _},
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

async fn status(boite: &Boite) -> Result<Said> {
    let answer = boite.call::<Status>(ThreadParams { thread_id: boite.thread()? }).await?;
    let mut lines = vec!["backend: agent-desktop".to_string()];
    lines.extend(refusal(&answer.support));
    match &answer.session {
        Some(session) => lines.extend(told(session)),
        None => lines.push("desktop: not started".into()),
    }
    Said::new(lines, &answer)
}

fn refusal(DesktopSupport { support, .. }: &DesktopSupport) -> Option<String> {
    support.reason.as_ref().map(|why| format!("no virtual desktop on this machine: {why}"))
}

fn told(session: &Session) -> Vec<String> {
    let hidden = if session.kind == Kind::Windows { "hidden " } else { "" };
    let mut lines = vec![format!("desktop: {hidden}{} {}x{}", session.display, session.width, session.height)];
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
    let mut session = opened(boite, "start").await?;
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

async fn opened(boite: &Boite, first: &str) -> Result<Session> {
    let answer = boite.call::<Status>(ThreadParams { thread_id: boite.thread()? }).await?;
    if let Some(why) = refusal(&answer.support) {
        bail!(why);
    }
    answer.session.with_context(|| format!("no desktop yet: boite desktop {first}"))
}

/// One command of `agent-desktop`, with its own output and exit code.
async fn drive(boite: &Boite, words: &[String]) -> Result<Said> {
    shared::refuse_always(words)?;
    // After `--` comes a text, never an option.
    let options = || words.iter().take_while(|word| *word != "--");
    let is_guide = GUIDES.contains(&words[0].as_str()) || options().any(|word| word == "--help" || word == "-h");
    let session = if is_guide { None } else { Some(opened(boite, "run <app> starts one with the app").await?) };
    let tool = boite.call::<Tool>(ThreadParams { thread_id: boite.thread()? }).await?.path;
    let mut command = match &session {
        Some(Session { kind: Kind::Windows, display, .. }) => {
            shared::refuse(words)?;
            let mut command = Command::new(env::current_exe()?);
            command.args(["desktop-run", display]).arg(tool);
            command
        }
        _ => Command::new(tool),
    };
    command.args(words);
    for (name, value) in session.iter().flat_map(|session| &session.env) {
        if value.is_empty() {
            command.env_remove(name)
        } else {
            command.env(name, value)
        };
    }
    let mut input = vec![];
    if options().any(|word| word == "--stdin") {
        io::stdin().take(INPUT + 1).read_to_end(&mut input)?;
        if input.len() as u64 > INPUT {
            bail!("--stdin takes at most {INPUT} bytes");
        }
    }
    let done = host::run(command, &input, PATIENCE).await?;
    let [mut output, mut errors] = [done.stdout, done.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
    if is_guide {
        (output, errors) = (in_our_words(&output), in_our_words(&errors));
    }
    let code = done.status.code().unwrap_or(1);
    let value = json!({ "stdout": output, "stderr": errors, "exitCode": code });
    Ok(Said { output, errors, code, value })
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
