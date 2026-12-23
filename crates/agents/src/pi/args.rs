//! The arguments of pi, read as pi 1.6.1 reads them: an option takes its value with it, whatever that value looks like.

/// They take the next argument, whatever it is.
const VALUED: [&str; 22] = [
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
    "--skill",
    "--prompt-template",
    "--theme",
    "-e",
];
const EXTENSION: &str = "--extension";
/// They take the next argument, unless it looks like an option.
const OPTIONAL: [&str; 4] = ["--mode", "--use-theme", "--tui-mode", "--list-models"];
/// They take nothing. Any other option takes the next argument, unless that is an option or a file.
const FLAGS: [&str; 26] = [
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
    "--offline",
];
const SHORT_FLAGS: [&str; 3] = ["-a", "--no-approve", "-na"];

/// The arguments one by one, each with the value it takes. What follows `--` stays together.
pub fn split(args: &[String]) -> Vec<&[String]> {
    let mut groups = vec![];
    let mut rest = args;
    while let Some(first) = rest.first() {
        let length = match &**first {
            "--" => rest.len(),
            option if rest.get(1).is_some_and(|next| takes(option, next)) => 2,
            _ => 1,
        };
        let (group, others) = rest.split_at(length);
        groups.push(group);
        rest = others;
    }
    groups
}

fn takes(option: &str, next: &str) -> bool {
    let (is_option, is_file) = (next.starts_with('-'), next.starts_with('@'));
    match option {
        EXTENSION => true,
        _ if VALUED.contains(&option) => true,
        _ if OPTIONAL.contains(&option) => !is_option && !(option == "--list-models" && is_file),
        "--print" | "-p" => !is_file && (!is_option || next.starts_with("---")),
        _ if FLAGS.contains(&option) || SHORT_FLAGS.contains(&option) || option.contains('=') => false,
        _ => option.starts_with("--") && !is_option && !is_file,
    }
}

/// The value that pi keeps for an option: the last one.
pub fn value<'a>(args: &'a [String], option: &str) -> Option<&'a str> {
    let groups = split(args).into_iter().rev();
    groups
        .filter_map(|group| <&[String; 2]>::try_from(group).ok())
        .find(|[name, _]| name == option)
        .map(|[_, value]| &**value)
}

/// They choose the conversation, which Boite does.
const CONVERSATION: [&str; 8] =
    ["--continue", "-c", "--resume", "-r", "--session", "--session-id", "--fork", "--no-session"];

/// The first of these arguments that pi would not start with, once Boite adds its own, or that would have it lose what
/// Boite says. The other word is what is right.
pub fn fault(args: &[String]) -> Option<(usize, String)> {
    let mut at = 0;
    let groups: Vec<(usize, &[String])> = split(args)
        .into_iter()
        .map(|group| {
            at += group.len();
            (at - group.len(), group)
        })
        .collect();
    let first = |is_it: &dyn Fn(&str, usize) -> bool| groups.iter().find(|(_, group)| is_it(&group[0], group.len()));
    let has_model = first(&|option, length| option == "--model" && length == 2).is_some();
    if let Some((at, _)) = first(&|option, _| option == "--api-key") {
        // pi takes it for whichever provider it starts on, and Boite may change that.
        let expected = "no --api-key: the provider's own variable in env (ANTHROPIC_API_KEY, OPENAI_API_KEY) or a pi \
                        /login";
        return Some((*at, expected.into()));
    }
    if let Some((at, group)) = first(&|option, _| CONVERSATION.contains(&option)) {
        return Some((*at, format!("no {}: Boite opens and resumes each thread's session itself", group[0])));
    }
    if let Some((at, _)) = first(&|option, length| option == "--provider" && length == 2 && !has_model) {
        return Some((*at, "--provider with a --model, or neither".into()));
    }
    if let Some((at, _)) = first(&|option, _| option == "--") {
        return Some((*at, "no --".into()));
    }
    // It would take the first argument of Boite for its value.
    let (at, group) = groups.last()?;
    let is_open = group.len() == 1 && (VALUED.contains(&&*group[0]) || group[0] == EXTENSION);
    is_open.then(|| (*at, format!("a value after {}", group[0])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_that_looks_like_an_option_stays_a_value() {
        let args = [
            "cli.js",
            "--append-system-prompt",
            "--model",
            "--mode",
            "rpc",
            "--model",
            "a",
            "--model",
            "b",
            "--x",
            "-y",
        ];
        let args = args.map(String::from);
        let groups: Vec<String> = split(&args).into_iter().map(|group| group.join(" ")).collect();
        let expected =
            ["cli.js", "--append-system-prompt --model", "--mode rpc", "--model a", "--model b", "--x", "-y"];
        assert_eq!(groups, expected);
        assert_eq!((value(&args, "--model"), value(&args, "--provider")), (Some("b"), None));
    }

    #[test]
    fn what_pi_would_not_start_with_is_refused() {
        let wrong = |args: &str| fault(&args.split_whitespace().map(String::from).collect::<Vec<_>>());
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
            assert_eq!(said(args), Some((at, expected.into())), "{args}");
        }
        for right in
            ["--append-system-prompt --continue", "--append-system-prompt --api-key", "--provider a --model b", ""]
        {
            assert_eq!(wrong(right), None, "{right}");
        }
        assert!(!wrong("--api-key secret").unwrap().1.contains("secret"));
    }
}
