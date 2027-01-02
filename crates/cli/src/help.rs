//! How the commands are written. `help/usage.txt` is all of it, for whoever reads, and what a command says of itself
//! when it was typed wrong is its own line there.

use crate::{
    args::{Usage, wrong},
    browser,
    commands::is_ours,
    desktop, device, view, window,
};
use anyhow::Result;

pub const USAGE: &str = include_str!("help/usage.txt");
/// The families that have more to say than their lines there, and the part of one that does.
const FAMILIES: &[(&str, &str)] = &[
    ("browser", browser::HELP),
    ("desktop", desktop::HELP),
    ("window", window::HELP),
    ("view", view::HELP),
    ("secret", include_str!("help/secret.txt")),
    ("workflow", include_str!("help/workflow.txt")),
    ("design", include_str!("help/design.txt")),
    ("logs", include_str!("help/logs.txt")),
    ("report", INCIDENTS),
    ("incidents", INCIDENTS),
    ("app", include_str!("help/app.txt")),
    ("contacts", include_str!("help/contacts.txt")),
    ("transcripts", include_str!("help/transcripts.txt")),
    ("mochi mail", include_str!("help/mail.txt")),
];
/// What an agent reads of a subject that is no command: the guide names it, and carries none of it.
const VISUALS: (&str, &str) = ("visuals", include_str!("help/visuals.txt"));
const INCIDENTS: &str = include_str!("help/incidents.txt");
/// The words that agents guess, and what each is.
const GUESSED: [(&str, &str); 2] = [
    ("council", "unknown command council: it is boite delegate council <request>"),
    ("version", "unknown command version: it is boite --version"),
];
/// What the manual leaves out, since `boite send` does it, and how it is written when it was typed wrong.
const UNLISTED: [(&str, &str, &str); 3] = [
    ("threads", "send", "boite threads send <thread> <text> [--wait] [--timeout <s>]"),
    ("threads", "reply", "boite threads reply <message-id> <text> [--wait] [--timeout <s>]"),
    ("delegate", "send", "boite delegate send <thread-id> <text>"),
];
/// How any of them is written.
const ANY: &str = "boite <command> [args] [--json]";

/// What there is to say of a command, or of all of them.
pub fn about(words: &[String]) -> Result<String> {
    let Some(family) = words.first() else { return Ok(USAGE.trim_end().into()) };
    if family == VISUALS.0 {
        return Ok(VISUALS.1.trim_end().into());
    }
    if !is_ours(family) {
        return Err(unknown(family, ""));
    }
    if family == "device" {
        return Ok(device::help());
    }
    if let Some((_, text)) = FAMILIES.iter().find(|(name, _)| name == family || *name == words.join(" ")) {
        return Ok(text.trim_end().into());
    }
    let action = words.get(1).map(String::as_str);
    let found = [entries(family, action), entries(family, None)].into_iter().find(|found| !found.is_empty());
    // The manual says nothing of `help` itself, nor of what the program starts by itself.
    let any = || format!("usage: {ANY}\nboite help lists the commands, and boite help <command> tells of one.");
    Ok(found.map_or_else(any, |found| found.join("\n\n")))
}

pub fn unknown(word: &str, why: &str) -> anyhow::Error {
    let plain = || wrong(format!("unknown command {word}{}{why}", if why.is_empty() { "" } else { ": " }));
    guessed(word).unwrap_or_else(plain)
}

/// What to type instead of a word that agents take for a command.
pub fn guessed(word: &str) -> Option<anyhow::Error> {
    let (_, message) = GUESSED.iter().find(|(guess, _)| *guess == word)?;
    Some(Usage { message: (*message).into(), is_whole: true }.into())
}

/// The lines under a command that was typed wrong.
pub fn hint(words: &[String]) -> String {
    match words.first().filter(|family| is_ours(family)) {
        Some(family) => {
            let line = synopsis(family, words.get(1).map(String::as_str));
            format!("usage: {line}\nSee boite {family} help.\n")
        }
        None => format!("usage: {ANY}\nSee boite help.\n"),
    }
}

/// The line of that action, else the one of the command without any. One that only has actions never gets that of
/// another action.
fn synopsis(family: &str, action: Option<&str>) -> String {
    let line = |entry: &String| entry.lines().next().and_then(|line| line.split("  ").next()).unwrap_or("").to_string();
    let is_bare = |line: &String| line.split(' ').nth(2).is_none_or(|word| word.starts_with(['<', '[', '-']));
    let unlisted = UNLISTED.iter().find(|(of, name, _)| *of == family && Some(*name) == action);
    if let Some((.., line)) = unlisted {
        return (*line).into();
    }
    let named = action.and_then(|action| entries(family, Some(action)).first().map(line));
    let bare = || entries(family, None).iter().map(line).find(is_bare);
    named.or_else(bare).unwrap_or_else(|| format!("boite {family} <action> [args] [--json]"))
}

/// What the manual says of a command, or of one action of it. A line for `allow|deny` is shown as the one asked for.
fn entries(family: &str, action: Option<&str>) -> Vec<String> {
    let (mut found, mut is_prose) = (vec![], false);
    for entry in split(USAGE) {
        let first = entry.lines().next().unwrap_or_default().trim();
        // From a sentence to the next line that is described, or to a blank one, no line is that of a command.
        if first.starts_with(|it: char| it.is_ascii_uppercase()) {
            is_prose = true;
        } else if first.contains("  ") {
            is_prose = false;
        }
        let mut words = first.split_whitespace();
        let (own, next) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        let is = |all: &str, one: &str| all.split('|').any(|word| word == one);
        if !is_prose && is(own, family) && action.is_none_or(|action| is(next, action)) {
            found.push(format!("boite {family}{}", &entry.trim()[own.len()..]));
        }
        is_prose &= !entry.lines().skip(1).any(|line| line.trim().is_empty() || !line.starts_with(' '));
    }
    found
}

/// Each command with the lines under it, which stand further in.
fn split(text: &str) -> Vec<String> {
    let mut entries: Vec<String> = vec![];
    for line in text.trim_end().lines() {
        let begins = line.strip_prefix("  ").is_some_and(|rest| !rest.is_empty() && !rest.starts_with(' '));
        match entries.last_mut().filter(|_| !begins) {
            Some(entry) => *entry += &format!("\n{line}"),
            None => entries.push(line.into()),
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::{USAGE, about, hint, split};
    use crate::commands::is_command;

    fn of(words: &str) -> Vec<String> {
        words.split(' ').map(ToString::to_string).collect()
    }

    #[test]
    fn every_line_is_a_command_that_exists() {
        assert!(USAGE.len() <= 21_200, "{} bytes", USAGE.len());
        let lines = split(USAGE).into_iter().map(|entry| entry.trim().lines().next().unwrap_or_default().to_string());
        for line in lines.filter(|line| line.starts_with(|it: char| it.is_ascii_lowercase()) && line.contains("  ")) {
            let written = line.split("  ").next().unwrap_or_default();
            let mut words = written.split(' ').take_while(|word| !word.starts_with(['<', '[', '-', '(']));
            let (family, action) = (words.next().unwrap_or_default(), words.next());
            for family in family.split('|').filter(|family| !family.starts_with("usage")) {
                for action in action.map_or(vec![None], |all| all.split('|').map(Some).collect()) {
                    let typed: Vec<_> = [family].into_iter().chain(action).collect();
                    assert!(is_command(&of(&typed.join(" "))), "boite {}", typed.join(" "));
                }
            }
        }
    }

    #[test]
    fn a_command_says_its_own_line() {
        for (words, line) in [
            ("where", "boite where"),
            ("allow", "boite allow <id> <request-id>"),
            ("deny", "boite deny <id> <request-id>"),
            ("task add", "boite task add <text>"),
            ("task nope", "boite task <action> [args] [--json]"),
            ("ask", "boite ask <question> [option ...]"),
            ("threads send", "boite threads send <thread> <text> [--wait] [--timeout <s>]"),
            ("threads reply", "boite threads reply <message-id> <text> [--wait] [--timeout <s>]"),
            ("delegate send", "boite delegate send <thread-id> <text>"),
        ] {
            let family = words.split(' ').next().unwrap();
            assert_eq!(hint(&of(words)), format!("usage: {line}\nSee boite {family} help.\n"));
        }
        assert_eq!(hint(&[]), hint(&of("nope")));
    }

    #[test]
    fn a_family_is_told_apart_from_the_rest() {
        let projects = about(&of("projects")).unwrap();
        assert!(projects.starts_with("boite projects  ") && !projects.contains("boite threads"), "{projects}");
        assert!(about(&of("mochi")).unwrap().contains("boite mochi remember <fact>"));
        // A subject that is no command: the guide of an agent sends it here.
        assert!(
            about(&of("visuals")).unwrap().contains("sankey-beta") && about(&of("proof")).unwrap().contains("capture")
        );
        assert_eq!(about(&of("nope")).unwrap_err().to_string(), "unknown command nope");
    }
}
