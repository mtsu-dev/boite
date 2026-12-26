//! The commands that read some options and words and no other. One that is left out in silence is taken for done: a
//! council meets without the role that was given to a member, and is paid for.

use crate::{
    args::{Args, COMMON, wrong},
    council,
};
use anyhow::Result;

const LOGS: &[&str] =
    &["--limit", "--level", "--min-level", "--since", "--origin", "--search", "--turn", "--mine", "--anonymize"];

const ONLY: &[(&str, &[&str])] = &[
    ("delegate council", &["--models", "--effort", "--timeout", "--request-id", "--request-file", "--role"]),
    ("delegate council again", &["--request-id", "--request-file", "--send-changes"]),
    ("delegate council table", &[]),
    ("threads ask", &["--contact", "--to", "--new", "--share", "--wait", "--timeout"]),
    ("transcripts", &["--query", "--limit"]),
    ("transcripts list", &["--query", "--limit"]),
    ("transcripts failures", &["--query", "--limit"]),
    ("transcripts read", &["--session", "--after", "--kinds", "--query", "--limit"]),
    ("secret list", &[]),
    ("secret ask", &["--why", "--placeholder", "--timeout", "--request-id"]),
    ("secret write", &["--env-file", "--key", "--allow-unignored"]),
    ("secret run", &["--as"]),
    ("secret pipe", &["--check"]),
    ("secret revoke", &[]),
    ("window", &[]),
    ("window list", &[]),
    ("window screenshot", &["--id", "--process", "--title", "--output", "--max", "--crop"]),
    ("window clip", &["--id", "--process", "--title", "--output", "--max", "--seconds", "--fps"]),
    ("window watch", &["--id", "--process", "--title"]),
    ("window close", &[]),
    ("app list", &[]),
    ("app read", &[]),
    ("app create", &["--mission", "--state"]),
    ("app update", &["--version", "--mission", "--name"]),
    ("app save", &["--version", "--state-version", "--state"]),
    ("app restore", &["--version"]),
    ("app remove", &["--version"]),
    ("app open", &[]),
    ("app pin", &[]),
    ("app unpin", &[]),
    ("app request", &[]),
    ("app revoke", &[]),
    ("logs", LOGS),
    ("logs list", LOGS),
    ("logs problems", &["--since"]),
    ("logs export", &["--since", "--focus", "--out"]),
    ("issue draft", &["--title", "--description", "--description-file", "--no-logs"]),
    ("issue submit", &["--title", "--description", "--description-file", "--no-logs"]),
    ("view check", &["--script", "--scheme"]),
    ("plugin add", &["--ref", "--why"]),
    ("plugin dev", &["--remove"]),
    ("design list", &[]),
    ("design create", &["--slug", "--from-project"]),
    ("design open", &["--frame"]),
    ("design inspect", &[]),
    ("design delete", &[]),
    ("design frame add", &["--title", "--file", "--width", "--height", "--device"]),
    ("design frame link", &["--label"]),
    ("design frame remove", &[]),
    ("design import", &["--kind", "--slug", "--title", "--token"]),
    ("design extract", &["--slug"]),
    ("design resolve", &["--reopen"]),
];

/// How many words these read. The others say it themselves, or have a text that takes all of them.
const WORDS: &[(&str, usize)] = &[
    ("threads inbox", 0),
    ("threads read", 1),
    ("threads log", 1),
    ("threads wait", 1),
    ("threads contacts", 0),
    ("thread show", 1),
    ("thread stop", 1),
    ("thread done", 1),
    ("thread archive", 1),
    ("thread unarchive", 1),
    ("thread remove", 1),
    ("contacts view", 0),
    ("contacts list", 0),
    ("contacts chat", 2),
    ("contacts connect", 2),
    ("questions", 1),
    ("permissions", 1),
    ("allow", 2),
    ("deny", 2),
    ("mochi routines", 0),
    ("mochi unschedule", 1),
    ("mochi triggers", 0),
    ("mochi untrigger", 1),
    ("mochi trigger-test", 1),
    ("mochi watch", 1),
    ("mochi unwatch", 1),
    ("server check", 0),
    ("server update", 0),
    ("server cancel", 0),
];

/// Refuses the first word or option that the command which was called does not read.
pub fn check(args: &Args, called: &str) -> Result<()> {
    let most = WORDS.iter().find(|(names, _)| *names == called).map(|(_, most)| *most);
    if let Some(word) = most.and_then(|most| args.words.get(most)) {
        return Err(wrong(format!("{called} does not take {word:?}")));
    }
    let Some((_, read)) = ONLY.iter().find(|(names, _)| *names == called) else { return Ok(()) };
    match args.names().find(|name| !read.contains(name) && !COMMON.contains(name)) {
        Some(name) => Err(wrong(refusal(called, name, read))),
        None => Ok(()),
    }
}

fn refusal(called: &str, name: &str, read: &[&str]) -> String {
    let family = called.split(' ').next().unwrap_or_default();
    match family {
        "delegate" => of_councils(name),
        "transcripts" | "window" => format!("unknown flag {name}; boite {family} help lists them"),
        _ if read.is_empty() => format!("{called}: unknown flag {name} (takes no flags)"),
        _ => format!("{called}: unknown flag {name} (expected: {})", read.join(", ")),
    }
}

/// Its usage has three commands, and whoever writes to one often means another.
pub fn of_councils(name: &str) -> String {
    format!("delegate council: unknown flag {name}; {}", council::USAGE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::is_command;

    #[test]
    fn what_a_command_does_not_read_is_refused() {
        for (called, typed, told) in [
            (
                "delegate council again",
                "c1 x --request-id r --models a,b",
                Some("delegate council: unknown flag --models; boite"),
            ),
            ("delegate council", "x --models a,b --worktree", Some("delegate council: unknown flag --worktree; boite")),
            ("delegate council table", "c1 --timeout 3", Some("delegate council: unknown flag --timeout; boite")),
            ("delegate council table", "c1 --json --thread t", None),
            ("design list", "--title x", Some("design list: unknown flag --title (takes no flags)")),
            ("secret run", "r --as K --timeout 3", Some("secret run: unknown flag --timeout (expected: --as)")),
            ("transcripts", "--query x --last 3", Some("unknown flag --last; boite transcripts help lists them")),
            ("task add", "x --title y", None),
            ("thread remove", "thr_a thr_b", Some("thread remove does not take \"thr_b\"")),
            ("threads inbox", "all", Some("threads inbox does not take \"all\"")),
            ("allow", "thr_a req_a", None),
        ] {
            let (mut args, read) = Args::read(format!("{called} {typed}").split(' ').map(String::from));
            read.unwrap_or_else(|error| panic!("{called} {typed}: {error}"));
            args.take_words(called.split(' ').count());
            let said = check(&args, called).err().map(|error| error.to_string());
            let is_told = said
                .as_deref()
                .zip(told)
                .map_or(said.is_none() && told.is_none(), |(said, told)| said.starts_with(told));
            assert!(is_told, "{called} {typed}: {said:?}");
        }
        for called in ONLY.iter().map(|(called, _)| called).chain(WORDS.iter().map(|(called, _)| called)) {
            assert!(is_command(&called.split(' ').map(String::from).collect::<Vec<_>>()), "{called}");
        }
    }
}
