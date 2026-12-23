//! The arguments of pi, read as pi 1.6.1 reads them: an option takes its value with it, whatever that value looks like.

/// They take the next argument, whatever it is.
const VALUED: [&str; 23] = [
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
    "--extension",
    "-e",
];
/// They take the next argument, unless it looks like an option.
const OPTIONAL: [&str; 4] = ["--mode", "--use-theme", "--tui-mode", "--list-models"];
/// They take nothing. Any other option takes the next argument, unless that is an option or a file.
const FLAGS: [&str; 29] = [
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
];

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
        _ if needs_value(option) => true,
        _ if OPTIONAL.contains(&option) => !is_option && !(option == "--list-models" && is_file),
        "--print" | "-p" => !is_file && (!is_option || next.starts_with("---")),
        _ if FLAGS.contains(&option) || option.contains('=') => false,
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

/// Whether an option is nothing without a value.
pub fn needs_value(option: &str) -> bool {
    VALUED.contains(&option)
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
}
