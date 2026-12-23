//! The agents that a conversation starts as programs of a shell, which only what it has running tells of.

use crate::{
    error::Result,
    processes::{DRIFT, Trace},
    store::{Db, Document},
    turns::Run,
};
use api::{
    ThreadId,
    resources::ProcessRecord,
    team::{Native, NativeAgent, NativeSource, NativeStatus},
};
use std::iter;

const NAMES: [(&str, &str); 7] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
    ("pi", "pi"),
    ("grok", "Grok"),
    ("agy", "agy"),
    ("dsh", "DeepSeek Harness"),
];
/// The scripts of the agents that Node or Bun runs, once what comes before the name of the package is off.
const SCRIPTS: [(&str, &str); 3] = [("claude-code", "claude"), ("codex", "codex"), ("pi-coding-agent", "pi")];
/// The options of Node and Bun that take the next word.
const TAKES_ONE: [&str; 13] = [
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
/// What a process ends with when Boite or the group it is in ends it.
const STOPPED: i32 = 9;
/// The longest name of a model or of an effort.
const LONGEST: usize = 256;

/// What a command line says of the agent it starts. Never its words, nor any other text.
#[derive(Debug, PartialEq)]
struct Program {
    name: &'static str,
    model: Option<String>,
    effort: Option<String>,
}

pub fn of(db: &Db, thread: ThreadId) -> Result<Vec<NativeAgent>> {
    // What no look saw the end of, in a conversation without an agent, may have ended since.
    let is_live = db.find::<Run>(thread)?.is_some();
    Ok(among(&Trace::of(db, thread)?.0, is_live))
}

/// Whether what becomes of this process is to be told to who looks at the agents of its conversation.
pub fn is_one(record: &ProcessRecord) -> bool {
    record.parent_pid.is_some() && read(record).is_some()
}

/// Neither the agent of the conversation itself, which nothing known has started, nor what an agent starts itself with.
fn among(records: &[ProcessRecord], is_live: bool) -> Vec<NativeAgent> {
    let agent = |record: &ProcessRecord| {
        let Program { name, model, effort } = read(record)?;
        let was_there = |parent: &&ProcessRecord| {
            Some(parent.pid) == record.parent_pid
                && parent.started_at.0 <= record.started_at.0 + DRIFT.cast_signed()
                && parent.exited_at.is_none_or(|at| at >= record.started_at)
        };
        records.iter().find(was_there).filter(|parent| read(parent).is_none())?;
        let status = match (record.exited_at, record.exit_code) {
            (None, _) if is_live => NativeStatus::Running,
            (None, _) | (_, None) => NativeStatus::Unknown,
            (_, Some(0)) => NativeStatus::Done,
            (_, Some(STOPPED)) => NativeStatus::Stopped,
            (_, Some(_)) => NativeStatus::Error,
        };
        let id = format!("process:{}:{}:{}", record.thread_id, record.pid, record.started_at.0);
        let told = Native { id: id.clone(), name: Some(name.into()), task: None, model, status, result: None };
        Some(NativeAgent {
            told,
            tool_id: id,
            started_at: record.started_at,
            source: Some(NativeSource::Process),
            effort,
            finished_at: record.exited_at,
        })
    };
    // The last that started comes first in the records.
    records.iter().rev().filter_map(agent).collect()
}

fn read(record: &ProcessRecord) -> Option<Program> {
    let words = words(record.command_line.as_deref()?);
    let mut args = words.get(1..).unwrap_or_default();
    let mut program = base(&record.exe);
    if program == "node" || program == "bun" {
        let at = script(&program, args)?;
        program = package(args.get(at)?)?.into();
        args = &args[at + 1..];
    }
    let name = NAMES.iter().find(|(known, _)| *known == program)?.1;
    let has = |some: &[&str]| args.iter().any(|arg| some.contains(arg));
    // Looking at one, signing in, updating and setting it up give it no work.
    let works = !has(&["--version", "-v", "--help", "-h"])
        && match &*program {
            "codex" => has(&["exec", "e"]),
            "opencode" => has(&["run", "acp"]),
            "dsh" => has(&["headless"]),
            _ => has(&["--print", "-p", "--prompt", "--headless", "--input-format", "--mode"]),
        };
    let setting = || args.iter().find_map(|arg| arg.strip_prefix("model_reasoning_effort="));
    works.then(|| Program {
        name,
        model: option(args, &["--model", "-m"]),
        effort: option(args, &["--effort", "--thinking"]).or_else(|| Some(setting()?.replace(['"', '\''], ""))),
    })
}

/// Where the script that Node or Bun runs is among its words, unless it runs text or only checks a file.
fn script(program: &str, args: &[&str]) -> Option<usize> {
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let name = arg.split('=').next().unwrap_or_default();
        match *arg {
            "--" => return Some(at + 1),
            _ if !arg.starts_with('-') => return Some(at),
            _ if ["-e", "--eval", "-p", "--print"].contains(&name) => return None,
            "-c" | "--check" if program == "node" => return None,
            _ => at += 1 + usize::from(TAKES_ONE.contains(arg)),
        }
    }
    None
}

/// The agent whose package this script is of.
fn package(script: &str) -> Option<&'static str> {
    let path = script.replace('\\', "/").to_lowercase();
    let mut parts: Vec<_> = path.split('/').collect();
    let (name, kind) = parts.pop()?.rsplit_once('.')?;
    let is_script = ["js", "cjs", "mjs"].contains(&kind);
    if is_script && name == "bin" && parts.ends_with(&["@deepseek-ai", "dsh", "lib"]) {
        return Some("dsh");
    }
    parts.pop_if(|folder| *folder == "bin" || *folder == "dist");
    let known = SCRIPTS.iter().find(|(package, _)| parts.len() > 1 && parts.last() == Some(package));
    known.filter(|_| is_script && (name == "cli" || name == "codex")).map(|(_, program)| *program)
}

/// The name of a program, however the system writes it.
fn base(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    let bare = [".exe", ".cmd", ".ps1"].iter().find_map(|end| name.strip_suffix(end));
    bare.map_or_else(|| name.clone(), str::to_string)
}

/// What follows one of `flags`, in the next word or after a sign in the same one.
fn option(args: &[&str], flags: &[&str]) -> Option<String> {
    let mut told = args.iter().enumerate().filter_map(|(at, arg)| match arg.split_once('=') {
        _ if flags.contains(arg) => Some(args.get(at + 1).copied()),
        Some((flag, value)) if flags.contains(&flag) => Some(Some(value)),
        _ => None,
    });
    Some(told.next()??.chars().take(LONGEST).collect())
}

fn words(line: &str) -> Vec<&str> {
    let mut rest = line.trim_start();
    let next = || {
        let first = rest.chars().next()?;
        let quoted = Some(first).filter(|it| *it == '"' || *it == '\'').and_then(|it| rest[1..].split_once(it));
        let (word, after) =
            quoted.unwrap_or_else(|| rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len())));
        rest = after.trim_start();
        Some(word)
    };
    iter::from_fn(next).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::Time;

    fn record(pid: u32, exe: &str, line: &str) -> ProcessRecord {
        ProcessRecord {
            pid,
            parent_pid: Some(1),
            thread_id: ThreadId::new(),
            exe: exe.into(),
            command_line: Some(line.into()),
            started_at: Time(2_000),
            exited_at: None,
            exit_code: None,
            cpu_ms: None,
            peak_memory_bytes: None,
            io_bytes: None,
        }
    }

    fn shell() -> ProcessRecord {
        ProcessRecord { parent_pid: None, started_at: Time(1_000), ..record(1, "bash", "bash review.sh") }
    }

    /// They are kept with the last one first.
    fn seen(mut records: Vec<ProcessRecord>) -> Vec<NativeAgent> {
        records.reverse();
        among(&records, true)
    }

    #[test]
    fn a_program_that_is_given_work_is_an_agent() {
        const CLAUDE: &str = r#"claude.exe --print --model opus --effort xhigh "Review""#;
        let node = |pid, script: &str| record(pid, "/usr/bin/node", &format!("node {script}"));
        let over =
            |code, record: ProcessRecord| ProcessRecord { exited_at: Some(Time(10_000)), exit_code: code, ..record };
        let codex = r#"/opt/node_modules/@openai/codex/bin/codex.js exec --model reviewer -c model_reasoning_effort="high" "Review""#;
        let pi =
            "/opt/node_modules/@earendil-works/pi-coding-agent/dist/cli.js --print --model reviewer --thinking=high";
        let bun = "bun --preload /tmp/preload.js /opt/@anthropic-ai/claude-code/cli.js --print --effort high 'Review'";
        let agents = seen(vec![
            shell(),
            record(2, "claude.exe", CLAUDE),
            node(3, codex),
            over(Some(0), record(4, "/usr/bin/opencode", "opencode run -m provider/reviewer Review")),
            over(Some(1), node(5, pi)),
            over(None, record(6, "grok.exe", "grok.exe --prompt Review")),
            node(7, &format!("--require /tmp/preload.js --import /tmp/init.mjs --conditions development {codex}")),
            record(8, "/usr/bin/bun", bun),
            over(Some(STOPPED), record(9, r"C:\Tools\Claude.EXE", CLAUDE)),
            node(10, "/opt/node_modules/@deepseek-ai/dsh/lib/bin.js headless Review"),
        ]);
        let brief = |agent: &NativeAgent| {
            let told = agent.told.clone();
            (told.name.unwrap(), told.model.unwrap_or_default(), agent.effort.clone().unwrap_or_default(), told.status)
        };
        let is = |name: &str, model: &str, effort: &str, status| {
            (name.to_string(), model.to_string(), effort.to_string(), status)
        };
        let expected = [
            is("Claude Code", "opus", "xhigh", NativeStatus::Running),
            is("Codex", "reviewer", "high", NativeStatus::Running),
            is("OpenCode", "provider/reviewer", "", NativeStatus::Done),
            is("pi", "reviewer", "high", NativeStatus::Error),
            is("Grok", "", "", NativeStatus::Unknown),
            is("Codex", "reviewer", "high", NativeStatus::Running),
            is("Claude Code", "", "high", NativeStatus::Running),
            is("Claude Code", "opus", "xhigh", NativeStatus::Stopped),
            is("DeepSeek Harness", "", "", NativeStatus::Running),
        ];
        assert_eq!(agents.iter().map(brief).collect::<Vec<_>>(), expected);
        assert_eq!((agents[2].finished_at, agents[0].finished_at), (Some(Time(10_000)), None));
        assert!(
            agents[0].told.id.starts_with("process:thr_") && agents[0].told.id.ends_with(":2:2000"),
            "{}",
            agents[0].told.id
        );
        let left = among(&[record(2, "claude", CLAUDE), shell()], false);
        assert_eq!(left[0].told.status, NativeStatus::Unknown);
    }

    #[test]
    fn neither_the_agent_itself_nor_a_word_of_one_nor_a_look_at_one_is() {
        let work = "claude --print";
        let root = ProcessRecord { parent_pid: Some(0), started_at: Time(1_000), ..record(1, "claude", work) };
        let shell = ProcessRecord { pid: 3, started_at: Time(2_000), ..record(3, "pwsh.exe", "pwsh.exe review.ps1") };
        let under = |pid, exe: &str, line: &str| ProcessRecord {
            parent_pid: Some(3),
            started_at: Time(3_000),
            ..record(pid, exe, line)
        };
        let child = under(4, "claude", work);
        let ids = |agents: Vec<NativeAgent>| {
            let pid = |agent: NativeAgent| agent.told.id.split(':').nth(2).map(str::to_string);
            agents.into_iter().filter_map(pid).collect::<Vec<_>>()
        };
        let wrapper = record(2, "claude", work);
        let look = under(5, "claude", "claude --version");
        let search = under(6, "rg", r#"rg "claude --print""#);
        let text = under(7, "node", "node -e claude-code/cli.js --print");
        assert_eq!(ids(seen(vec![root, wrapper, shell.clone(), child.clone(), look, search, text])), ["4"]);
        // Its parent was written down by another clock than its own.
        let rounded = ProcessRecord { started_at: Time(3_900), ..shell.clone() };
        assert_eq!(ids(seen(vec![rounded, child.clone()])), ["4"]);
        // The number of its parent was given again, or its parent was gone before it started.
        let later = ProcessRecord { started_at: Time(6_000), ..shell.clone() };
        let gone = ProcessRecord { exited_at: Some(Time(2_500)), ..shell };
        assert!(seen(vec![child.clone(), later]).is_empty());
        assert!(seen(vec![gone, child]).is_empty());
    }
}
