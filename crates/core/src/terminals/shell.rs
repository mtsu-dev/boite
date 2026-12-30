//! The shell of this machine: how it starts, how it marks its prompts, where it keeps its commands.

use crate::{App, agent, error::Result};
use agents::Env;
use api::{
    ThreadId,
    agent::env::{THREAD, TOKEN, URL},
    terminals::{Shell, ShellKind},
};
use host::{Left, Size, Spec};
use std::{
    env, fs,
    io::{Read, Seek, SeekFrom},
    iter,
    path::{Path, PathBuf},
    process,
};

const BASH: &str = include_str!("bash.sh");
const POWERSHELL: &str = include_str!("powershell.ps1");

/// How much of a history file is read, from its end, and how many commands are given.
const READ: u64 = 512 << 10;
const GIVEN: usize = 500;

/// What a person set in this variable, if anything.
fn set(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|set| !set.is_empty()).map(PathBuf::from)
}

/// The program, its arguments, and what it is.
pub fn found() -> (PathBuf, Vec<String>, String, ShellKind) {
    let (program, args) = set("BOITE_TERMINAL_SHELL").map_or_else(host::shell, |chosen| (chosen, vec![]));
    let name = program.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let kind = match &*name {
        "pwsh" | "powershell" => ShellKind::Powershell,
        "cmd" => ShellKind::Cmd,
        _ => ShellKind::Posix,
    };
    let args = if kind == ShellKind::Powershell { vec!["-NoLogo".into()] } else { args };
    (program, args, name, kind)
}

/// What a person's shell and commands are given: `boite`, which speaks of this conversation when they name none. They
/// are no agent, even where one started this core.
pub fn around(app: &App, thread: Option<ThreadId>) -> Result<Env> {
    let mut env = agent::command(app, env::var_os("PATH").unwrap_or_default())?;
    env.extend([(URL.into(), None), (TOKEN.into(), None), (THREAD.into(), thread.map(|thread| thread.to_string()))]);
    Ok(env)
}

/// A shell a person types into. Where it starts is left to whoever asks.
pub fn spec(app: &App, size: Size, thread: Option<ThreadId>) -> Result<(Spec, Shell)> {
    let (program, mut args, name, kind) = found();
    let integrated = match (kind, &*name) {
        _ if set("BOITE_TERMINAL_INTEGRATION").is_some_and(|set| set.as_os_str() == "0") => false,
        (ShellKind::Powershell, _) => {
            let script = script(&app.dir, "powershell.ps1", POWERSHELL)?.replace('\'', "''");
            let load = format!("Invoke-Expression (Get-Content -Raw -LiteralPath '{script}')");
            args.extend(["-NoExit".into(), "-Command".into(), load]);
            true
        }
        // A login shell takes no file to start from.
        (ShellKind::Posix, "bash") if args.is_empty() => {
            args.extend(["--rcfile".into(), script(&app.dir, "bash.sh", BASH)?, "-i".into()]);
            true
        }
        (ShellKind::Posix | ShellKind::Cmd, _) => false,
    };
    let looks = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
    let mut env = around(app, thread)?;
    env.extend(looks.map(|(name, value)| (name.into(), Some(value.into()))));
    // A person who types `git` on a Mac without it is told by the system how to get it.
    env.extend(host::hushed().map(|(name, _)| (name.into(), None)));
    let (program, terminal) = (program.to_string_lossy().into_owned(), Some(size));
    let spec = Spec { program, args, env, terminal, left: Left::GoesOn, ..Spec::default() };
    Ok((spec, Shell { name, kind, integrated }))
}

/// The same shell, which runs a command before anything is typed. What that draws stays above the first prompt.
pub fn after(app: &App, size: Size, first: Vec<String>) -> Result<(Spec, Shell)> {
    let (mut spec, shell) = spec(app, size, None)?;
    match shell.kind {
        ShellKind::Posix => {
            let quoted = |word: &String| format!("'{}'", word.replace('\'', r"'\''"));
            let own: Vec<_> = iter::once(&spec.program).chain(&spec.args).map(quoted).collect();
            // What runs first is no person, and opens no window of the system for want of git. The shell after it may.
            let (mut both, hushed) = (String::from("\"$@\"\n"), host::hushed());
            spec.env.extend(hushed.map(|(name, value)| (name.into(), value.map(Into::into))));
            both.extend(hushed.map(|(name, _)| format!("unset {name}\n")));
            both.extend(["exec ", &own.join(" ")]);
            spec.args = ["-c".into(), both, "sign-in".into()].into_iter().chain(first).collect();
            spec.program = "/bin/sh".into();
        }
        ShellKind::Powershell => {
            let words = first.iter().map(|word| format!(" '{}'", word.replace('\'', "''")));
            // The script that marks the prompts comes last in what it starts with.
            spec.args.last_mut().expect("it is given its script").extend(iter::once("; &".into()).chain(words));
        }
        ShellKind::Cmd => spec.args.extend(iter::once("/K".into()).chain(first)),
    }
    Ok((spec, shell))
}

/// Puts a script where a shell can read it.
fn script(dir: &Path, name: &str, text: &str) -> Result<String> {
    let file = dir.join(name);
    if fs::read_to_string(&file).ok().as_deref() != Some(text) {
        // A shell that starts now reads one or the other, never half of one.
        let part = dir.join(format!("{name}.{}", process::id()));
        fs::write(&part, text).and_then(|()| fs::rename(&part, &file)).map_err(anyhow::Error::from)?;
    }
    Ok(file.to_string_lossy().into_owned())
}

/// Where a shell that named no file keeps its commands, when it is one that Boite can read.
pub fn usual_history(shell: &Shell) -> Option<PathBuf> {
    let home = env::home_dir()?;
    if shell.kind == ShellKind::Powershell {
        let roams = set("APPDATA").map(|folder| folder.join("Microsoft/Windows/PowerShell"));
        let stays = || set("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join("powershell");
        return Some(roams.unwrap_or_else(stays).join("PSReadLine/ConsoleHost_history.txt"));
    }
    (shell.name == "bash").then(|| set("HISTFILE").unwrap_or_else(|| home.join(".bash_history")))
}

/// The history file a shell named on its screen.
pub fn history_file(screen: &str) -> Option<&str> {
    let (_, rest) = screen.split_once("\x1b]633;P;HistoryFile=")?;
    rest.split_once(['\x07', '\x1b']).map(|(file, _)| file).filter(|file| !file.is_empty())
}

pub fn history(file: &Path, kind: ShellKind) -> Vec<String> {
    let read = || {
        let mut file = fs::File::open(file)?;
        let cut = file.metadata()?.len().saturating_sub(READ);
        file.seek(SeekFrom::Start(cut))?;
        let mut bytes = vec![];
        file.read_to_end(&mut bytes)?;
        // The first line is half a command when the start was left out.
        let whole = if cut > 0 { bytes.iter().position(|byte| *byte == b'\n').map_or(0, |end| end + 1) } else { 0 };
        std::io::Result::Ok(String::from_utf8_lossy(&bytes[whole..]).into_owned())
    };
    // A shell nothing was typed in yet has no file.
    read().map(|text| commands(&text, kind)).unwrap_or_default()
}

/// The commands of a history file, the last first, each once.
fn commands(text: &str, kind: ShellKind) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    let mut goes_on = false;
    for line in text.lines() {
        // PowerShell ends a line with a backtick when the command has another, bash dates a command on a line before.
        let continued = kind == ShellKind::Powershell && line.ends_with('`');
        let line = if continued { &line[..line.len() - 1] } else { line };
        let date =
            line.strip_prefix('#').is_some_and(|date| !date.is_empty() && date.bytes().all(|c| c.is_ascii_digit()));
        match all.last_mut().filter(|_| goes_on) {
            Some(last) => *last = format!("{last}\n{line}"),
            None if kind == ShellKind::Posix && date => {}
            None => all.push(line.into()),
        }
        goes_on = continued;
    }
    let mut given: Vec<String> = vec![];
    for command in all.iter().rev().map(|command| command.trim_end()).filter(|command| !command.trim().is_empty()) {
        if given.len() < GIVEN && !given.iter().any(|known| known == command) {
            given.push(command.into());
        }
    }
    given
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_file_gives_each_command_once() {
        assert_eq!(commands("#1700000000\nls\n#x\nmake\n\nls\n", ShellKind::Posix), ["ls", "make", "#x"]);
        assert_eq!(commands("one `\ntwo\nthree\n", ShellKind::Powershell), ["three", "one \ntwo"]);
    }

    #[test]
    fn a_shell_names_its_history_file() {
        assert_eq!(history_file("$ \x1b]633;P;HistoryFile=/a b/c\x07$ "), Some("/a b/c"));
        assert_eq!(history_file("\x1b]633;P;HistoryFile=/ha"), None);
    }
}
