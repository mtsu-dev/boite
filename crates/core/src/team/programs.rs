//! The agents that an agent starts as programs, told by their command lines. Of those, what names an agent, its model
//! and its effort is all that is read, never what it was asked.

use api::{
    resources::ProcessRecord,
    team::{NativeAgent, NativeSource, NativeStatus, NativeUpdate},
};

const AGENTS: [(&str, &str); 7] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
    ("pi", "pi"),
    ("grok", "Grok"),
    ("agy", "agy"),
    ("dsh", "DeepSeek Harness"),
];
/// The options of node and bun whose value is the next word.
const VALUED: [&str; 13] = [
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
    "-c",
    "--config",
];
/// The code of a program that was ended from outside.
const KILLED: i32 = 9;

/// Those among the processes of a conversation, whose list begins with the last that started. The agent of the
/// conversation is none of them, nor is what a launcher of one starts. `is_there`: that agent still runs.
pub fn agents(records: &[ProcessRecord], is_there: bool) -> Vec<NativeAgent> {
    let agent = |record: &ProcessRecord| {
        let Program { name, model, effort } = Program::of(record)?;
        // Another process may have its number since.
        let parent = records.iter().find(|parent| {
            Some(parent.pid) == record.parent_pid
                && parent.started_at <= record.started_at
                && parent.exited_at.is_none_or(|ended| ended >= record.started_at)
        });
        if Program::of(parent?).is_some() {
            return None;
        }
        let status = match (record.exited_at, record.exit_code) {
            (None, _) if is_there => NativeStatus::Running,
            (None, _) | (_, None) => NativeStatus::Unknown,
            (_, Some(0)) => NativeStatus::Done,
            (_, Some(KILLED)) => NativeStatus::Stopped,
            _ => NativeStatus::Error,
        };
        let id = format!("process:{}:{}:{}", record.thread_id, record.pid, record.started_at.0);
        let about = NativeUpdate { id: id.clone(), name: Some(name.into()), task: None, model, status, result: None };
        let (started_at, finished_at) = (record.started_at, record.exited_at);
        Some(NativeAgent { about, tool_id: id, started_at, source: Some(NativeSource::Process), effort, finished_at })
    };
    records.iter().rev().filter_map(agent).collect()
}

/// An agent at work, by its command line.
struct Program {
    name: &'static str,
    model: Option<String>,
    effort: Option<String>,
}

impl Program {
    fn of(record: &ProcessRecord) -> Option<Self> {
        let line = words(record.command_line.as_deref()?);
        let mut args = line.get(1..)?;
        let mut command = record.exe.rsplit(['/', '\\']).next()?.to_lowercase();
        if let Some(name) = [".exe", ".cmd", ".ps1"].iter().find_map(|end| command.strip_suffix(end)) {
            command = name.into();
        }
        if matches!(&*command, "node" | "bun") {
            let script = script(args, command == "node")?;
            (command, args) = (module(args[script])?.into(), &args[script + 1..]);
        }
        let (_, name) = AGENTS.into_iter().find(|(known, _)| *known == command)?;
        let has = |words: &[&str]| args.iter().any(|arg| words.contains(arg));
        let works = match &*command {
            // It says what it is, signs in or is set up.
            _ if has(&["--version", "-v", "--help", "-h"]) => false,
            "codex" => has(&["exec", "e"]),
            "opencode" => has(&["run", "acp"]),
            "dsh" => has(&["headless"]),
            _ => has(&["--print", "-p", "--prompt", "--headless", "--input-format", "--mode"]),
        };
        let effort = || args.iter().find_map(|arg| arg.strip_prefix("model_reasoning_effort="));
        let effort = value(args, &["--effort", "--thinking"])
            .or_else(|| Some(effort()?.replace(['"', '\''], "").chars().take(64).collect()));
        works.then(|| Self { name, model: value(args, &["--model", "-m"]), effort })
    }
}

/// The value of the first of these options.
fn value(args: &[&str], names: &[&str]) -> Option<String> {
    let value = args.iter().enumerate().find_map(|(at, arg)| match arg.split_once('=') {
        _ if names.contains(arg) => Some(args.get(at + 1).copied().unwrap_or_default()),
        Some((name, value)) if names.contains(&name) => Some(value),
        _ => None,
    })?;
    Some(value.chars().take(256).collect()).filter(|value: &String| !value.is_empty())
}

/// Where the script is among what node or bun is started with, if it runs one.
fn script(args: &[&str], is_node: bool) -> Option<usize> {
    let mut at = 0;
    loop {
        let arg = *args.get(at)?;
        if arg == "--" {
            return (at + 1 < args.len()).then_some(at + 1);
        }
        if !arg.starts_with('-') {
            return Some(at);
        }
        let name = arg.split('=').next().unwrap_or(arg);
        if ["-e", "--eval", "-p", "--print"].contains(&name) || is_node && ["-c", "--check"].contains(&arg) {
            return None;
        }
        at += if VALUED.contains(&arg) { 2 } else { 1 };
    }
}

/// The agent that a script is the program of.
fn module(path: &str) -> Option<&'static str> {
    let path = path.replace('\\', "/").to_lowercase();
    let path = [".js", ".cjs", ".mjs"].iter().find_map(|end| path.strip_suffix(end))?;
    if path.ends_with("/@deepseek-ai/dsh/lib/bin") {
        return Some("dsh");
    }
    let folder = ["/cli", "/codex"].iter().find_map(|end| path.strip_suffix(end))?;
    let folder = ["/bin", "/dist"].iter().find_map(|end| folder.strip_suffix(end)).unwrap_or(folder);
    let packages = [("/claude-code", "claude"), ("/codex", "codex"), ("/pi-coding-agent", "pi")];
    packages.into_iter().find(|(package, _)| folder.ends_with(package)).map(|(_, command)| command)
}

/// The words of a command line, without the quotes around some.
fn words(mut line: &str) -> Vec<&str> {
    let mut words = vec![];
    loop {
        line = line.trim_start();
        let Some(first) = line.chars().next() else { return words };
        let quoted =
            Some(first).filter(|first| matches!(first, '"' | '\'')).and_then(|quote| line[1..].split_once(quote));
        let (word, rest) =
            quoted.unwrap_or_else(|| line.split_at(line.find(char::is_whitespace).unwrap_or(line.len())));
        words.push(word);
        line = rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use NativeStatus::*;
    use api::{ThreadId, Time};

    fn record(pid: u32, parent: u32, line: &str) -> ProcessRecord {
        ProcessRecord {
            pid,
            parent_pid: Some(parent),
            thread_id: ThreadId::new(),
            exe: line.split(' ').next().unwrap().into(),
            command_line: Some(line.into()),
            started_at: Time(pid.into()),
            exited_at: None,
            exit_code: None,
            cpu_ms: None,
            peak_memory_bytes: None,
            io_bytes: None,
        }
    }

    /// The name, the model, the effort and the state of what `records` has of agents, the first that started first.
    fn found(records: Vec<ProcessRecord>, is_there: bool) -> Vec<(String, String, String, NativeStatus)> {
        let records: Vec<_> = records.into_iter().rev().collect();
        let shown = |NativeAgent { about, effort, .. }: NativeAgent| {
            let text = Option::unwrap_or_default;
            (text(about.name), text(about.model), text(effort), about.status)
        };
        agents(&records, is_there).into_iter().map(shown).collect()
    }

    #[test]
    fn a_command_line_tells_which_agent_works() {
        let shell = || record(1, 0, "bash review.sh");
        let cases = [
            (r#"claude.exe --print --model opus --effort xhigh "Review""#, Some(("Claude Code", "opus", "xhigh"))),
            (
                r#"/usr/bin/node --require /tmp/a.js --conditions development /opt/node_modules/@openai/codex/bin/codex.js exec --model=reviewer -c model_reasoning_effort="high" "Review""#,
                Some(("Codex", "reviewer", "high")),
            ),
            (r#"/usr/bin/opencode run -m provider/reviewer "Review""#, Some(("OpenCode", "provider/reviewer", ""))),
            (
                r"node C:\node_modules\@earendil-works\pi-coding-agent\dist\cli.js -p --thinking high",
                Some(("pi", "", "high")),
            ),
            ("bun --preload /tmp/a.js /opt/@anthropic-ai/claude-code/cli.js --print", Some(("Claude Code", "", ""))),
            ("node /opt/@deepseek-ai/dsh/lib/bin.mjs headless", Some(("DeepSeek Harness", "", ""))),
            ("grok.exe --prompt 'Review it'", Some(("Grok", "", ""))),
            ("claude.exe --version", None),
            ("codex login", None),
            ("node -e /opt/codex/cli.js exec", None),
            (r#"rg "claude --print""#, None),
        ];
        for (line, expected) in cases {
            let expected = expected.map(|(name, model, effort)| (name.into(), model.into(), effort.into(), Running));
            assert_eq!(found(vec![shell(), record(2, 1, line)], true), Vec::from_iter(expected), "{line}");
        }
    }

    #[test]
    fn a_program_ends_as_its_code_says_and_is_known_by_its_parent() {
        let line = "claude --print";
        let shell = || record(1, 0, "bash review.sh");
        let ended = |code| ProcessRecord { exited_at: Some(Time(9)), exit_code: code, ..record(2, 1, line) };
        for (code, expected) in [(Some(0), Done), (Some(1), Error), (Some(KILLED), Stopped), (None, Unknown)] {
            assert_eq!(found(vec![shell(), ended(code)], true)[0].3, expected);
        }
        assert_eq!(found(vec![shell(), record(2, 1, line)], false)[0].3, Unknown);
        // The agent of the conversation, what a launcher starts, and one whose parent was not seen.
        assert!(found(vec![record(1, 0, line), record(2, 1, line)], true).is_empty());
        assert!(found(vec![record(2, 1, line)], true).is_empty());
        let gone = ProcessRecord { exited_at: Some(Time(1)), ..shell() };
        assert!(found(vec![gone, record(2, 1, line)], true).is_empty());
    }
}
