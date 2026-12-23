//! The agent programs a command line can start to do work, told by how they are called. Never by what a prompt or an
//! output says.

use crate::words;
use api::resources::ProcessRecord;

const NAMES: [(&str, &str); 7] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
    ("pi", "pi"),
    ("grok", "Grok"),
    ("agy", "agy"),
    ("dsh", "DeepSeek Harness"),
];
/// The options of Node and Bun that another word follows.
const FOLLOWED: [&str; 12] = [
    "-r",
    "--require",
    "--import",
    "--loader",
    "--experimental-loader",
    "-C",
    "--conditions",
    "--preload",
    "--env-file",
    "--env-file-if-exists",
    "--cwd",
    "--config",
];
/// The scripts Node and Bun run for an agent, by the end of their path.
const SCRIPTS: [(&str, &str); 4] =
    [("/claude-code/", "claude"), ("/codex/", "codex"), ("/pi-coding-agent/", "pi"), ("/@deepseek-ai/dsh/lib/", "dsh")];

/// An agent at work, as its command line describes it.
#[derive(Debug, PartialEq)]
pub struct Program {
    pub name: &'static str,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// Whether what becomes of this process is to be told to who looks at the agents of its conversation.
pub fn is_one(record: &ProcessRecord) -> bool {
    record.parent_pid.is_some() && read(record).is_some()
}

pub fn read(record: &ProcessRecord) -> Option<Program> {
    let line = split(record.command_line.as_deref()?);
    let (mut program, mut said) = (base(&record.exe), line.get(1..)?);
    if program == "node" || program == "bun" {
        (program, said) = script(&program, said)?;
    }
    let name = NAMES.iter().find(|(known, _)| *known == program)?.1;
    let says = |words: &[&str]| said.iter().any(|word| words.contains(&word.as_str()));
    let is_at_work = match &*program {
        "codex" => says(&["exec", "e"]),
        "opencode" => says(&["run", "acp"]),
        "dsh" => says(&["headless"]),
        _ => says(&["--print", "-p", "--prompt", "--headless", "--input-format", "--mode"]),
    };
    // One that only tells of itself does no work.
    if !is_at_work || says(&["--version", "-v", "--help", "-h"]) {
        return None;
    }
    let told = said.iter().find_map(|word| word.strip_prefix("model_reasoning_effort="));
    let effort = option(said, &["--effort", "--thinking"]).or_else(|| told.map(|it| it.replace(['"', '\''], "")));
    Some(Program { name, model: option(said, &["--model", "-m"]), effort })
}

/// The agent that Node or Bun runs, and what is said to it.
fn script<'a>(runner: &str, said: &'a [String]) -> Option<(String, &'a [String])> {
    let mut at = 0;
    while let Some(word) = said.get(at).filter(|word| word.starts_with('-')) {
        let option = word.split('=').next().unwrap_or_default();
        // It runs the code of the line itself, or only reads a script.
        let is_none = ["-e", "--eval", "-p", "--print"].contains(&option)
            || runner == "node" && ["-c", "--check"].contains(&&**word);
        if is_none {
            return None;
        }
        at += 1 + usize::from(FOLLOWED.contains(&&**word) || word == "-c");
        if word == "--" {
            break;
        }
    }
    let path = said.get(at)?.replace('\\', "/").to_lowercase();
    let (folder, file) = path.rsplit_once('/')?;
    let is_start =
        ["cli.js", "cli.mjs", "cli.cjs", "codex.js", "codex.mjs", "codex.cjs", "bin.js", "bin.mjs", "bin.cjs"];
    let folder = format!("{folder}/");
    let folder = folder.strip_suffix("bin/").or(folder.strip_suffix("dist/")).unwrap_or(&folder);
    let program = SCRIPTS.iter().find(|(end, _)| folder.ends_with(end)).filter(|_| is_start.contains(&file))?.1;
    Some((program.into(), &said[at + 1..]))
}

fn option(said: &[String], names: &[&str]) -> Option<String> {
    let found = said.iter().enumerate().find_map(|(at, word)| {
        let after = |name: &&str| word.strip_prefix(name)?.strip_prefix('=').map(String::from);
        if names.contains(&word.as_str()) { said.get(at + 1).cloned() } else { names.iter().find_map(after) }
    });
    found.map(|word| words::start(&word, 256))
}

/// The name of a program, without its folder and what Windows adds to it.
fn base(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    let ends = [".exe", ".cmd", ".ps1"];
    ends.iter().find_map(|end| name.strip_suffix(end)).map_or(name.clone(), String::from)
}

/// The words of a command line, those in quotes whole.
fn split(line: &str) -> Vec<String> {
    let (mut words, mut rest) = (vec![], line.trim_start());
    while let Some(first) = rest.chars().next() {
        let quoted = Some(first).filter(|first| matches!(first, '"' | '\'')).and_then(|quote| {
            let (word, rest) = rest[1..].split_once(quote)?;
            Some((word, rest))
        });
        let (word, after) = quoted.unwrap_or_else(|| rest.split_once(char::is_whitespace).unwrap_or((rest, "")));
        words.push(word.into());
        rest = after.trim_start();
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{ThreadId, Time};

    fn told(exe: &str, line: &str) -> Option<(&'static str, Option<String>, Option<String>)> {
        let record = ProcessRecord {
            pid: 2,
            parent_pid: Some(1),
            thread_id: ThreadId::new(),
            exe: exe.into(),
            command_line: Some(line.into()),
            started_at: Time(1),
            exited_at: None,
            exit_code: None,
            cpu_ms: None,
            peak_memory_bytes: None,
            io_bytes: None,
        };
        read(&record).map(|program| (program.name, program.model, program.effort))
    }

    #[test]
    fn an_agent_at_work_is_told_by_how_it_was_called() {
        let is = |exe: &str, line: &str, name, model: Option<&str>, effort: Option<&str>| {
            assert_eq!(told(exe, line), Some((name, model.map(Into::into), effort.map(Into::into))), "{line}");
        };
        let modules = "/opt/node_modules";
        is(
            "claude.exe",
            r#"claude.exe --print --model opus --effort xhigh "Review""#,
            "Claude Code",
            Some("opus"),
            Some("xhigh"),
        );
        let codex = format!(
            "{modules}/@openai/codex/bin/codex.js exec --model small -c model_reasoning_effort=\"high\" \"Go\""
        );
        is("/usr/bin/node", &format!("node {codex}"), "Codex", Some("small"), Some("high"));
        is(
            "/usr/bin/node",
            &format!("node --require /tmp/a.js --import /tmp/b.mjs {codex}"),
            "Codex",
            Some("small"),
            Some("high"),
        );
        is("/usr/bin/opencode", r#"opencode run -m maker/small "Go""#, "OpenCode", Some("maker/small"), None);
        let pi = format!(
            "node {modules}/@earendil-works/pi-coding-agent/dist/cli.js --print --model=small --thinking high Go"
        );
        is("/usr/bin/node", &pi, "pi", Some("small"), Some("high"));
        is("grok.exe", r#"grok.exe --prompt "Go""#, "Grok", None, None);
        let claude =
            format!("bun --preload /tmp/a.js {modules}/@anthropic-ai/claude-code/cli.js --print --effort high Go");
        is("/usr/bin/bun", &claude, "Claude Code", None, Some("high"));
    }

    #[test]
    fn what_only_names_an_agent_is_none() {
        for (exe, line) in [
            ("claude.exe", "claude.exe --version"),
            ("claude", "claude"),
            ("codex", "codex login"),
            ("rg", r#"rg "claude --print""#),
            ("node", r#"node -e "claude --print""#),
            ("node", "node /srv/cli.js --print"),
        ] {
            assert_eq!(told(exe, line), None, "{line}");
        }
    }
}
