//! What was typed after `boite`: words, and options that begin with `--`. An agent reads what is wrong and types it
//! again, so each mistake names the option and what it takes.

use crate::{browser, commands::is_plugins, desktop, only};
use anyhow::Result;
use api::ThreadId;
use std::{fmt, str::FromStr};

/// A command that was typed wrong: it ends with 2, and its message is followed by how the command is written.
#[derive(Debug)]
pub struct Usage {
    pub message: String,
    /// The message says it all.
    pub is_whole: bool,
}

impl fmt::Display for Usage {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str(&self.message)
    }
}

impl std::error::Error for Usage {}

/// Ends a function because of how its command was typed.
#[macro_export]
macro_rules! usage {
    ($($message:tt)+) => {
        return Err($crate::args::wrong(format!($($message)+)))
    };
}

pub fn wrong(message: impl Into<String>) -> anyhow::Error {
    Usage { message: message.into(), is_whole: false }.into()
}

/// What follows an option.
#[derive(Clone, Copy, PartialEq)]
enum Takes {
    Nothing,
    Text,
    Number,
}

/// The options that every command knows, and takes or leaves: one that means nothing to it is no mistake.
const EVERYWHERE: [(Takes, &[&str]); 3] = [
    (
        Takes::Nothing,
        &["--json", "--multiple", "--worktree", "--wait", "--archived", "--skip", "--refresh", "--decide"],
    ),
    (Takes::Number, &["--timeout", "--last", "--before", "--offset", "--limit"]),
    (
        Takes::Text,
        &[
            "--thread",
            "--data-dir",
            "--core",
            "--channel",
            "--level",
            "--request-id",
            "--title",
            "--open",
            "--name",
            "--not-done",
            "--review",
            "--project",
            "--why",
            "--domain",
            "--instructions-file",
            "--picture",
            "--machine",
            "--entry",
            "--model",
            "--effort",
            "--account",
            "--speed",
            "--profile",
            "--mochi",
            "--context",
            "--keep",
            "--drop",
            "--tools",
            "--rules",
            "--rules-file",
        ],
    ),
];

/// Those of one family or of some of its commands, those that nothing follows, and those that a value does.
const OF_SOME: &[(&str, &[&str], &[&str])] = &[
    ("answer", &[], &["--text"]),
    ("thread done|model", &["--now"], &[]),
    ("threads", &[], &["--tool"]),
    ("threads ask", &["--new", "--share"], &["--contact", "--to"]),
    ("delegate list|status", &["--details"], &[]),
    ("delegate council", &["--send-changes"], &["--models", "--request-file", "--role"]),
    ("workflow show|status", &["--details"], &[]),
    ("report", &[], &["--body", "--priority", "--tag", "--fingerprint"]),
    ("incidents", &[], &["--body", "--priority", "--tag", "--fingerprint", "--status", "--query", "--note", "--pr"]),
    ("server channel", &["--yes"], &[]),
    ("device close", &["--shutdown"], &[]),
    ("device screenshot", &[], &["--output"]),
    ("device open", &[], &["--platform"]),
    ("view check", &[], &["--script", "--scheme"]),
    ("secret", &["--allow-unignored"], &["--placeholder", "--env-file", "--key", "--as", "--check"]),
    ("plugin", &[], &["--ref", "--remove"]),
    ("app", &[], &["--mission", "--state", "--version", "--state-version"]),
    ("transcripts", &[], &["--query", "--session", "--after", "--kinds"]),
    ("window", &[], &["--id", "--process", "--output", "--max", "--crop", "--seconds", "--fps"]),
    ("issue", &["--no-logs"], &["--description", "--description-file"]),
    (
        "logs",
        &["--mine", "--anonymize"],
        &["--min-level", "--since", "--origin", "--search", "--turn", "--focus", "--out"],
    ),
    (
        "design",
        &["--from-project", "--reopen"],
        &["--slug", "--frame", "--file", "--width", "--height", "--device", "--label", "--kind", "--token"],
    ),
    ("mochi", &[], &["--key"]),
    ("mochi notice", &[], &["--access"]),
    ("settings", &[], &["--instructions"]),
];

/// The words that name a mochi's commands. The last two are those of its older guides.
const MOCHI: [&str; 3] = ["mochi", "bot", "agent"];
/// The commands of a mochi whose options are read with their text.
const READ_THEIR_OWN: [&str; 6] = ["remember", "new-session", "memory", "recall", "open", "tidy"];
/// Those that every command takes, wherever they stand.
pub const COMMON: [&str; 5] = ["--json", "--thread", "--data-dir", "--core", "--channel"];
const LEVELS: [&str; 4] = ["debug", "info", "warn", "error"];
/// The most characters of an answer that one page has, and the most rows of anything else.
const LONGEST: (u32, u32) = (16_000, 1000);

#[derive(Debug, Default)]
pub struct Args {
    pub words: Vec<String>,
    /// How many of the words came before `--`, which makes text of all that follows it.
    pub before_text: Option<usize>,
    options: Vec<(String, String)>,
    pub asks_help: bool,
}

impl Args {
    pub fn read(typed: impl IntoIterator<Item = String>) -> (Self, Result<()>) {
        let (mut args, mut typed) = (Self::default(), typed.into_iter().peekable());
        let mut read = Ok(());
        while read.is_ok()
            && let Some(word) = typed.next()
        {
            if args.asks_a_desktop_for_help(&word) {
                args.asks_help = true;
            } else if args.is_in_text() {
                args.words.push(word);
            } else if word == "--" {
                args.before_text = Some(args.words.len());
                args.words.extend(typed.by_ref());
            } else if word == "--help" || word == "-h" {
                args.asks_help = true;
            } else {
                read = args.take(word, &mut typed);
            }
        }
        args.end_a_text();
        args.words = canonical(args.words);
        (args, read)
    }

    /// Whether the command's own text has begun: an option there is a part of it.
    fn is_in_text(&self) -> bool {
        match self.family() {
            "browser" => browser::is_text(&self.words[1..]),
            "desktop" => !self.asks_help && desktop::is_text(&self.words[1..]),
            // It is gone: whatever is asked of it, the answer is what took its place.
            "delegate" => self.words.get(1).is_some_and(|action| action == "debate"),
            family => is_plugins(family),
        }
    }

    /// `browser fill @e1 hello --thread thr_x`: whoever adds the conversation last does not mean to type it. After `--`,
    /// it is text all the same.
    fn end_a_text(&mut self) {
        let [family, text @ .., option, id] = &self.words[..] else { return };
        let is_last = self.before_text.is_none() && text.iter().all(|word| word != "--");
        if family == "browser" && option == "--thread" && is_last && id.parse::<ThreadId>().is_ok() {
            self.options.push((option.clone(), id.clone()));
            self.words.truncate(self.words.len() - 2);
        }
    }

    /// Boite tells how a command of `agent-desktop` is written, but not how the program it starts is.
    fn asks_a_desktop_for_help(&self, word: &str) -> bool {
        let is_its_own = self.words.get(1).is_some_and(|action| action != "run" || self.words.len() == 2);
        let is_text = self.words.iter().any(|word| word == "--");
        self.family() == "desktop" && is_its_own && !is_text && matches!(word, "--help" | "-h")
    }

    fn family(&self) -> &str {
        match self.words.first().map_or("", String::as_str) {
            "agents" => "threads",
            word if MOCHI.contains(&word) => MOCHI[0],
            word => word,
        }
    }

    fn take(&mut self, word: String, typed: &mut std::iter::Peekable<impl Iterator<Item = String>>) -> Result<()> {
        // These have a grammar of their own, once their command is known.
        let reads_its_own = match (self.family(), self.words.get(1)) {
            ("browser" | "desktop", Some(_)) => true,
            ("mochi", Some(action)) => READ_THEIR_OWN.contains(&action.as_str()),
            _ => false,
        };
        if !word.starts_with("--") || (reads_its_own && !COMMON.contains(&word.as_str())) {
            self.words.push(word);
            return Ok(());
        }
        let (name, given) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (word.as_str(), None),
        };
        let name = if name == "--bot" || name == "--agent" { "--mochi" } else { name };
        if name == "--full" && self.words.starts_with(&["thread".into(), "show".into()]) {
            let message = "thread show has no --full; read the whole conversation with boite threads read <thread>";
            return Err(Usage { message: message.into(), is_whole: true }.into());
        }
        let Some(takes) = self.takes(name) else {
            if self.is_council() {
                return Err(wrong(only::of_councils(name)));
            }
            usage!("unknown flag {word}")
        };
        let value = match takes {
            Takes::Nothing if given.is_some() => usage!("{name} takes no value"),
            Takes::Nothing => String::new(),
            Takes::Text | Takes::Number => {
                let value = given.or_else(|| typed.next_if(|next| !next.starts_with("--")));
                value.filter(|value| !value.is_empty()).ok_or_else(|| wrong(format!("{name} needs a value")))?
            }
        };
        self.check(name, takes, &value)?;
        self.options.push((name.into(), value));
        Ok(())
    }

    fn is_council(&self) -> bool {
        self.words.starts_with(&["delegate".into(), "council".into()])
    }

    fn takes(&self, name: &str) -> Option<Takes> {
        let everywhere = EVERYWHERE.iter().find(|(_, names)| names.contains(&name)).map(|(takes, _)| *takes);
        let action = self.words.get(1).map_or("", String::as_str);
        let is_of = |own: &str| match own.split_once(' ') {
            Some((family, actions)) => family == self.family() && actions.split('|').any(|own| own == action),
            None => own == self.family(),
        };
        let own = OF_SOME.iter().filter(|(own, ..)| is_of(own));
        everywhere.or_else(|| {
            own.flat_map(|(_, alone, valued)| [(alone, Takes::Nothing), (valued, Takes::Text)])
                .find_map(|(names, takes)| names.contains(&name).then_some(takes))
        })
    }

    fn check(&self, name: &str, takes: Takes, value: &str) -> Result<()> {
        // A council tells its own limits.
        if takes == Takes::Number
            && !self.is_council()
            && !value.parse::<f64>().is_ok_and(|value| value.is_finite() && value >= 0.0)
        {
            usage!("{name} needs a number, got {value}");
        }
        let is_result = self.words.starts_with(&["delegate".into(), "result".into()]);
        let most = if is_result { LONGEST.0 } else { LONGEST.1 };
        match name {
            "--limit" if !value.parse().is_ok_and(|value: u32| (1..=most).contains(&value)) => {
                usage!("--limit needs an integer from 1 to {most}")
            }
            "--level" if !LEVELS.contains(&value) => usage!("--level expects debug, info, warn or error"),
            "--channel" if !["stable", "dev"].contains(&value) => usage!("unknown channel {value}"),
            _ => Ok(()),
        }
    }

    /// The words that may name a command. What follows `--` is what it was given, unless that is all there is.
    pub fn naming(&self) -> &[String] {
        let before = self.before_text.filter(|before| *before > 0);
        &self.words[..before.unwrap_or(self.words.len())]
    }

    /// Takes the words of the command itself, once it is known: what is left is what it was given.
    pub fn take_words(&mut self, length: usize) -> String {
        self.before_text = self.before_text.map(|before| before.saturating_sub(length));
        self.words.drain(..length).collect::<Vec<_>>().join(" ")
    }

    /// The options that were given.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.options.iter().map(|(name, _)| name.as_str())
    }

    pub fn has(&self, option: &str) -> bool {
        self.text(option).is_some()
    }

    pub fn text(&self, option: &str) -> Option<&str> {
        self.options.iter().rev().find(|(name, _)| *name == option).map(|(_, value)| value.as_str())
    }

    pub fn own(&self, option: &str) -> Option<String> {
        self.text(option).map(str::to_string)
    }

    /// Every value of an option that may come several times.
    pub fn all(&self, option: &str) -> impl Iterator<Item = &str> {
        self.options.iter().filter(move |(name, _)| *name == option).map(|(_, value)| value.as_str())
    }

    pub fn value<T: FromStr>(&self, option: &str) -> Result<Option<T>> {
        self.read_as(option, |text| text.parse().ok(), |text| format!("{option} cannot be {text:?}"))
    }

    /// A whole number that the core takes only between two others.
    pub fn within<T: FromStr + PartialOrd + fmt::Display>(&self, option: &str, least: T, most: T) -> Result<Option<T>> {
        let told = format!("{option} needs an integer from {least} to {most}");
        let read = |text: &str| text.parse().ok().filter(|value| (&least..=&most).contains(&value));
        self.read_as(option, read, |_| told.clone())
    }

    /// The same, for an option with words of its own for what it takes.
    pub fn read_as<T>(
        &self,
        option: &str,
        read: impl Fn(&str) -> Option<T>,
        told: impl Fn(&str) -> String,
    ) -> Result<Option<T>> {
        self.text(option).map(|text| read(text).ok_or_else(|| wrong(told(text)))).transpose()
    }

    /// What the words ask to be told about, when that is all they ask.
    pub fn help(&self) -> Option<Vec<String>> {
        let own = &self.words[..self.before_text.unwrap_or(self.words.len())];
        let words: Vec<_> = self.words.iter().map(String::as_str).collect();
        // The text of a command that takes one, where a lone `help` asks for this rather than for work on that word.
        let is_help = |from: usize| words.len() == from + 1 && own.last().is_some_and(|word| word == "help");
        let about = |words: &[&str]| Some(words.iter().map(ToString::to_string).collect());
        match words[..] {
            ["help", ..] if !own.is_empty() => Some(canonical(own[1..].to_vec())),
            ["delegate", "spawn"] if own.len() == 2 => about(&["delegate"]),
            ["delegate", "spawn", "help"] if is_help(2) => about(&["delegate"]),
            ["delegate", "council", "help"] if is_help(2) => about(&["delegate", "council"]),
            ["thread", "new", "help"] if is_help(2) => about(&["thread"]),
            ["thread", "new", _, "help"] if is_help(3) => about(&["thread"]),
            ["workflow", "run" | "check" | "start" | "extend", "help"] if is_help(2) => about(&["workflow"]),
            ["delegate", "spawn", ..] if self.asks_help => about(&["delegate"]),
            _ if self.asks_help => Some(own.to_vec()),
            [family, "help"] if is_help(1) && !is_plugins(family) => about(&[family]),
            [first @ ("settings" | "mochi"), second @ ("mochi" | "mail"), "help"] if is_help(2) => {
                about(&[first, second])
            }
            // Those that do nothing by themselves tell of what they can.
            ["app" | "mochi" | "design" | "secret" | "view" | "window" | "workflow"] => about(&words),
            _ => None,
        }
    }
}

/// The words of a command as it is called today, whichever of its names was typed.
fn canonical(mut words: Vec<String>) -> Vec<String> {
    let own: Vec<_> = words.iter().take(2).map(String::as_str).collect();
    let (place, name) = match own[..] {
        [word, ..] if MOCHI.contains(&word) => (0, "mochi"),
        ["agents", ..] => (0, "threads"),
        ["settings", word] if MOCHI.contains(&word) => (1, "mochi"),
        ["workflow", "status"] => (1, "show"),
        _ => return words,
    };
    words[place] = name.into();
    words
}

/// What an option names, one after the other with a comma between.
pub fn listed(all: &str) -> impl Iterator<Item = &str> {
    all.split(',').map(str::trim).filter(|one| !one.is_empty())
}

#[cfg(test)]
mod tests {
    use super::Args;

    fn read(typed: &str) -> Args {
        let (args, read) = Args::read(typed.split(' ').map(ToString::to_string));
        read.unwrap_or_else(|error| panic!("{typed}: {error}"));
        args
    }

    #[test]
    fn words_and_options_come_apart() {
        let args = read("ask --multiple Which? --thread=t --last 3 -- --json");
        assert_eq!(args.words, ["ask", "Which?", "--json"]);
        assert_eq!((args.text("--thread"), args.value::<u32>("--last").unwrap()), (Some("t"), Some(3)));
        assert!(args.has("--multiple") && !args.has("--json"));
        assert_eq!(read("delegate council -- table").naming(), ["delegate", "council"]);
        assert_eq!(read("-- where").naming(), ["where"]);
    }

    #[test]
    fn a_mistake_names_the_option_and_what_it_takes() {
        for (typed, told) in [
            ("where --no-such", "unknown flag --no-such"),
            ("task add --slug x", "unknown flag --slug"),
            ("delegate spawn --role x", "unknown flag --role"),
            ("thread stop --now", "unknown flag --now"),
            ("thread new --title", "--title needs a value"),
            ("thread new --title --json", "--title needs a value"),
            ("delegate wait --timeout -1", "--timeout needs a number, got -1"),
            ("delegate result a b --limit 16001", "--limit needs an integer from 1 to 16000"),
            ("threads --limit 1001", "--limit needs an integer from 1 to 1000"),
            ("logs --level loud", "--level expects debug, info, warn or error"),
            ("where --channel nightly", "unknown channel nightly"),
        ] {
            let (_, read) = Args::read(typed.split(' ').map(ToString::to_string));
            assert_eq!(read.unwrap_err().to_string(), told, "{typed}");
        }
    }

    #[test]
    fn the_text_of_a_command_is_not_read() {
        for (typed, words) in [
            ("browser fill #q --json --tab", 5),
            ("browser run -- batch.js --core", 4),
            ("desktop run app --json --help", 5),
            ("desktop click @e1 --json", 4),
            ("desktop type @e1 -- --help", 5),
            ("standup --json --help", 3),
        ] {
            let args = read(typed);
            assert_eq!((args.words.len(), args.has("--json"), args.asks_help), (words, false, false), "{typed}");
        }
    }

    #[test]
    fn the_conversation_may_be_named_after_a_text() {
        let id = api::ThreadId::new();
        for (typed, words, is_named) in [
            (format!("browser fill @e1 two words --thread {id}"), 5, true),
            (format!("browser run - --thread {id}"), 3, true),
            (format!("browser fill @e1 -- --thread {id}"), 6, false),
            ("browser fill @e1 the option --thread".into(), 6, false),
            ("browser fill @e1 say --thread twice".into(), 6, false),
        ] {
            let args = read(&typed);
            assert_eq!((args.words.len(), args.text("--thread").is_some()), (words, is_named), "{typed}");
        }
    }

    #[test]
    fn older_names_are_those_of_today() {
        for (typed, words) in [
            ("bot memory", "mochi memory"),
            ("agents find x", "threads find x"),
            ("settings agent create Ada", "settings mochi create Ada"),
            ("workflow status run_1", "workflow show run_1"),
        ] {
            assert_eq!(read(typed).words.join(" "), words);
        }
        assert_eq!(read("settings mochi --bot Ada").text("--mochi"), Some("Ada"));
    }

    #[test]
    fn a_lone_help_is_no_work_to_do() {
        for (typed, about) in [
            ("help", Some("")),
            ("help bot", Some("mochi")),
            ("task help", Some("task")),
            ("task --help add", Some("task add")),
            ("delegate spawn", Some("delegate")),
            ("delegate spawn help", Some("delegate")),
            ("delegate spawn -- help", None),
            ("thread new boite help", Some("thread")),
            ("thread new boite help me", None),
            ("mochi mail help", Some("mochi mail")),
            ("window", Some("window")),
            ("todo add -- --help", None),
        ] {
            assert_eq!(read(typed).help().map(|about| about.join(" ")).as_deref(), about, "{typed}");
        }
    }
}
