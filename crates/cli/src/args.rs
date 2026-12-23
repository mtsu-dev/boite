//! What was typed after `boite`: words, and options that begin with `--`.

use anyhow::{Context, Result, bail};
use std::str::FromStr;

/// Every option, and whether a value follows it.
const OPTIONS: &[(&str, bool)] = &[
    ("--json", false),
    ("--thread", true),
    ("--data-dir", true),
    ("--project", true),
    ("--machine", true),
    ("--archived", false),
    ("--multiple", false),
    ("--open", true),
    ("--decide", false),
    ("--not-done", true),
    ("--review", true),
    ("--last", true),
    ("--state-version", true),
    ("--mission", true),
    ("--state", true),
    ("--version", true),
    ("--name", true),
    ("--title", true),
    ("--model", true),
    ("--effort", true),
    ("--account", true),
    ("--speed", true),
    ("--profile", true),
    ("--worktree", false),
    ("--context", true),
    ("--keep", true),
    ("--drop", true),
    ("--tools", true),
    ("--rules", true),
    ("--rules-file", true),
    ("--request-id", true),
    ("--request-file", true),
    ("--models", true),
    ("--role", true),
    ("--send-changes", false),
    ("--refresh", false),
    ("--details", false),
    ("--timeout", true),
    ("--limit", true),
    ("--why", true),
    ("--ref", true),
    ("--remove", true),
    ("--force", false),
    ("--mochi", true),
    ("--skip", false),
    ("--placeholder", true),
    ("--env-file", true),
    ("--key", true),
    ("--allow-unignored", false),
    ("--as", true),
    ("--check", true),
    ("--level", true),
    ("--min-level", true),
    ("--since", true),
    ("--origin", true),
    ("--search", true),
    ("--turn", true),
    ("--mine", false),
    ("--anonymize", false),
    ("--focus", true),
    ("--out", true),
    ("--description", true),
    ("--description-file", true),
    ("--no-logs", false),
    ("--body", true),
    ("--priority", true),
    ("--tag", true),
    ("--fingerprint", true),
    ("--status", true),
    ("--query", true),
    ("--now", false),
    ("--wait", false),
    ("--contact", true),
    ("--to", true),
    ("--new", false),
    ("--share", false),
    ("--before", true),
    ("--entry", true),
    ("--offset", true),
    ("--tool", true),
    ("--script", true),
    ("--scheme", true),
    ("--slug", true),
    ("--frame", true),
    ("--file", true),
    ("--width", true),
    ("--height", true),
    ("--device", true),
    ("--label", true),
    ("--from-project", false),
    ("--reopen", false),
    ("--domain", true),
    ("--replace", true),
    ("--section", true),
    ("--about", true),
    ("--access", true),
    ("--waiting", false),
    ("--waits", true),
    ("--due", true),
    ("--blocked", true),
    ("--see", true),
    ("--note", true),
    ("--instructions", true),
    ("--id", true),
    ("--process", true),
    ("--output", true),
    ("--max", true),
    ("--crop", true),
    ("--seconds", true),
    ("--fps", true),
    ("--platform", true),
    ("--shutdown", false),
    ("--session", true),
    ("--after", true),
    ("--kinds", true),
];
/// Those that say how to answer and for whom: every command takes them.
const COMMON: &[&str] = &["--json", "--thread", "--data-dir"];

/// Whether a value follows this word, when it is an option that every command takes.
pub fn common(word: &str) -> Option<bool> {
    let known = OPTIONS.iter().find(|(name, _)| *name == word && COMMON.contains(name));
    known.map(|(_, has_value)| *has_value)
}

#[derive(Debug, Default)]
pub struct Args {
    pub words: Vec<String>,
    /// How many of them came before `--`: only those name a command.
    plain: Option<usize>,
    options: Vec<(&'static str, String)>,
}

impl Args {
    /// After `--`, everything is a word.
    pub fn read(typed: impl IntoIterator<Item = String>) -> Result<Self> {
        let (mut args, mut typed) = (Self::default(), typed.into_iter());
        while let Some(word) = typed.next() {
            if word == "--" {
                args.plain = Some(args.words.len()).filter(|count| *count > 0);
                args.words.extend(typed);
                break;
            }
            if !word.starts_with("--") {
                args.words.push(word);
                continue;
            }
            let (name, given) = match word.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (word.as_str(), None),
            };
            let known = OPTIONS.iter().find(|(option, _)| *option == name);
            let value = match known.with_context(|| format!("unknown option {name}"))? {
                (_, true) => given.or_else(|| typed.next()).with_context(|| format!("{name} needs a value"))?,
                (_, false) if given.is_some() => bail!("{name} takes no value"),
                (_, false) => String::new(),
            };
            args.options.push((known.expect("just found").0, value));
        }
        Ok(args)
    }

    /// The words that may name a command.
    pub fn named(&self) -> &[String] {
        &self.words[..self.plain.unwrap_or(self.words.len())]
    }

    pub fn has(&self, option: &str) -> bool {
        self.text(option).is_some()
    }

    pub fn text(&self, option: &str) -> Option<&str> {
        debug_assert!(OPTIONS.iter().any(|(known, _)| *known == option), "{option} is not in the table");
        self.options.iter().rev().find(|(name, _)| *name == option).map(|(_, value)| value.as_str())
    }

    /// Every value of an option that may come several times.
    pub fn all(&self, option: &str) -> impl Iterator<Item = &str> {
        self.options.iter().filter(move |(name, _)| *name == option).map(|(_, value)| value.as_str())
    }

    pub fn value<T: FromStr>(&self, option: &str) -> Result<Option<T>> {
        let read = |text: &str| text.parse().ok().with_context(|| format!("{option} cannot be {text:?}"));
        self.text(option).map(read).transpose()
    }

    /// An option the command would silently ignore is a mistake.
    pub fn only(&self, allowed: &[&str]) -> Result<()> {
        match self.options.iter().find(|(name, _)| !allowed.contains(name) && !COMMON.contains(name)) {
            Some((name, _)) => bail!("this command takes no {name}"),
            None => Ok(()),
        }
    }
}

/// What an option names, one after the other with a comma between.
pub fn listed(all: &str) -> impl Iterator<Item = &str> {
    all.split(',').map(str::trim).filter(|one| !one.is_empty())
}

#[cfg(test)]
mod tests {
    use super::Args;

    #[test]
    fn words_and_options_come_apart() {
        let read = |typed: &[&str]| Args::read(typed.iter().map(ToString::to_string));
        let args = read(&["ask", "--multiple", "Which?", "--thread=t", "--last", "3", "--", "--json"]).unwrap();
        assert_eq!((&args.words[..], args.named().len()), (&["ask", "Which?", "--json"].map(String::from)[..], 2));
        assert_eq!((args.text("--thread"), args.value::<u32>("--last").unwrap()), (Some("t"), Some(3)));
        assert!(args.has("--multiple") && !args.has("--json"));
        assert_eq!(args.only(&["--multiple"]).unwrap_err().to_string(), "this command takes no --last");
        for wrong in [&["--no-such"][..], &["--title"], &["--json=1"]] {
            assert!(read(wrong).is_err(), "{wrong:?}");
        }
    }
}
