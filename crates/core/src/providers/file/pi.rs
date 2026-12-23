//! The arguments a file may give pi. Boite adds its own after them, and pi would read those otherwise, or start on
//! something else than what Boite asked for.

use super::field::{Checked, Field};

/// Options that take the next argument, whatever it is.
const TAKES: [&str; 23] = [
    "--provider",
    "--model",
    "--api-key",
    "--system-prompt",
    "--append-system-prompt",
    "--name",
    "-n",
    "--session",
    "--session-id",
    "--fork",
    "--session-dir",
    "--models",
    "--tools",
    "-t",
    "--exclude-tools",
    "-xt",
    "--thinking",
    "--export",
    "--extension",
    "-e",
    "--skill",
    "--prompt-template",
    "--theme",
];
/// Options that choose the session. `--session-dir` is none: the last one counts, and that is Boite's.
const SESSION: [&str; 8] =
    ["--continue", "-c", "--resume", "-r", "--session", "--session-id", "--fork", "--no-session"];
/// Options that take the next argument when it is none itself.
const MAY_TAKE: [&str; 4] = ["--mode", "--use-theme", "--tui-mode", "--list-models"];
/// Options that take nothing. Any other takes the next argument when it can be a value.
const TAKES_NOTHING: [&str; 31] = [
    "--help",
    "-h",
    "--version",
    "-v",
    "--continue",
    "-c",
    "--resume",
    "-r",
    "--no-session",
    "--no-tools",
    "-nt",
    "--no-builtin-tools",
    "-nbt",
    "--no-extensions",
    "-ne",
    "--no-mcp",
    "--no-skills",
    "-ns",
    "--no-prompt-templates",
    "-np",
    "--no-themes",
    "--no-context-files",
    "-nc",
    "--verbose",
    "--approve",
    "-a",
    "--no-approve",
    "-na",
    "--offline",
    "--print",
    "-p",
];

struct Word<'a> {
    at: usize,
    name: &'a str,
    has_value: bool,
}

/// The arguments as pi 1.6.1 reads them, each with whether it takes the one after it: a value that looks like an option
/// is a value.
fn options<'a>(args: &[&'a str]) -> Vec<Word<'a>> {
    let (mut all, mut at) = (vec![], 0);
    while let Some(name) = args.get(at).copied() {
        let has_value = args.get(at + 1).is_some_and(|next| takes(name, next));
        all.push(Word { at, name, has_value });
        if name == "--" {
            break;
        }
        at += 1 + usize::from(has_value);
    }
    all
}

fn takes(name: &str, next: &str) -> bool {
    match name {
        "--" => false,
        _ if TAKES.contains(&name) => true,
        "--list-models" => !next.starts_with(['-', '@']),
        _ if MAY_TAKE.contains(&name) => !next.starts_with('-'),
        "--print" | "-p" => !next.starts_with('@') && (!next.starts_with('-') || next.starts_with("---")),
        _ if name.starts_with("--") && !TAKES_NOTHING.contains(&name) && !name.contains('=') => {
            !next.starts_with(['-', '@'])
        }
        _ => false,
    }
}

pub fn check(args: &Field) -> Checked {
    let (words, fields) = (args.texts()?, args.list()?);
    let options = options(&words);
    let find = |wanted: &dyn Fn(&Word) -> bool| options.iter().find(|option| wanted(option));
    if let Some(key) = find(&|option| option.name == "--api-key") {
        return fields[key.at].wrong(
            "no --api-key: the provider's own variable in env (ANTHROPIC_API_KEY, OPENAI_API_KEY) or a pi /login",
            "pi binds --api-key to whichever provider it starts on, so Boite cannot keep it on one provider",
        );
    }
    if let Some(Word { at, name, .. }) = find(&|option| SESSION.contains(&option.name)) {
        return fields[*at].wrong(
            format!("no {name}: Boite opens and resumes each thread's session itself"),
            format!("pi would exit on {name} beside the session Boite gives it, or lose that session"),
        );
    }
    if let Some(provider) = find(&|option| option.name == "--provider" && option.has_value)
        && find(&|option| option.name == "--model" && option.has_value).is_none()
    {
        return fields[provider.at]
            .wrong("--provider with a --model, or neither", "pi 1.6.1 exits on --provider without --model");
    }
    if let Some(end) = find(&|option| option.name == "--") {
        return fields[end.at].wrong(
            "no --",
            "pi reads every argument after -- as text, so the session, mode and model Boite adds would be lost",
        );
    }
    match options.last() {
        Some(Word { at, name, has_value: false }) if TAKES.contains(name) => fields[*at].wrong(
            format!("a value after {name}"),
            format!("pi would read the next argument Boite adds as the value of {name}"),
        ),
        _ => Ok(()),
    }
}
