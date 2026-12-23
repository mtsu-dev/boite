//! The arguments a file may give pi. Boite adds its own after them, and pi would read those otherwise, or start on
//! something else than what Boite asked for.

use super::field::{Checked, Field};
use agents::pi::args::{needs_value, split};

/// Options that choose the session. `--session-dir` is none: the last one counts, and that is Boite's.
const SESSION: [&str; 8] =
    ["--continue", "-c", "--resume", "-r", "--session", "--session-id", "--fork", "--no-session"];

struct Word<'a> {
    at: usize,
    name: &'a str,
    has_value: bool,
}

/// The arguments as pi reads them, each with whether it takes the one after it: a value that looks like an option is a
/// value.
fn options(args: &[String]) -> Vec<Word<'_>> {
    let mut end = 0;
    let groups = split(args).into_iter();
    groups
        .map(|group| {
            end += group.len();
            Word { at: end - group.len(), name: &group[0], has_value: group.len() == 2 }
        })
        .collect()
}

pub fn check(args: &Field) -> Checked {
    let words: Vec<String> = args.texts()?.into_iter().map(String::from).collect();
    let fields = args.list()?;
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
        Some(Word { at, name, has_value: false }) if needs_value(name) => fields[*at].wrong(
            format!("a value after {name}"),
            format!("pi would read the next argument Boite adds as the value of {name}"),
        ),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_pi_would_not_start_with_is_refused() {
        let wrong = |args: &str| {
            let args = json!(args.split_whitespace().collect::<Vec<_>>());
            check(&Field::new("args", &args)).err().map(|wrong| (wrong.field, wrong.expected))
        };
        let said = |args: &str| wrong(args).map(|(at, expected)| (at, expected.split(':').next().unwrap().to_string()));
        for (args, at, expected) in [
            ("cli.js --provider b", 1, "--provider with a --model, or neither"),
            ("--provider b --append-system-prompt --model", 0, "--provider with a --model, or neither"),
            ("--model b/c --append-system-prompt", 2, "a value after --append-system-prompt"),
            ("--mode rpc --", 2, "no --"),
            ("-- --session", 0, "no --"),
            ("--mode rpc -r", 2, "no -r"),
            ("--session old.jsonl", 0, "no --session"),
            ("--model a --api-key secret", 2, "no --api-key"),
        ] {
            assert_eq!(said(args), Some((format!("args[{at}]"), expected.into())), "{args}");
        }
        for right in
            ["--append-system-prompt --continue", "--append-system-prompt --api-key", "--provider a --model b", ""]
        {
            assert_eq!(wrong(right), None, "{right}");
        }
    }
}
