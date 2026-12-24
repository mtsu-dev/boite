//! What an updater printed, and the line of it that says why it failed.

use crate::{accounts::logins::plain, words};

/// The lines of an output as a person reads them, none of them empty.
fn lines(output: &str) -> Vec<String> {
    plain(output).lines().map(|line| line.trim().to_string()).filter(|line| !line.is_empty()).collect()
}

fn has(line: &str, some: &[&str]) -> bool {
    let line = line.to_lowercase();
    some.iter().any(|word| line.contains(word))
}

/// Whether a line has the name of an error of the system, such as `EBUSY`. It counts in capitals only: `exit` is none.
fn has_code(line: &str) -> bool {
    let is_code =
        |word: &str| word.len() > 3 && word.starts_with('E') && word.bytes().all(|byte| byte.is_ascii_uppercase());
    line.split(|letter: char| !letter.is_ascii_alphanumeric()).any(is_code)
}

/// Why a command failed: the first line that names an error, else the last. Where there are errors, the output only
/// announces what was done.
pub fn why(output: &str, errors: &str) -> Option<String> {
    let said = Some(lines(errors)).filter(|lines| !lines.is_empty()).unwrap_or_else(|| lines(output));
    let named = |line: &&String| {
        has(line, &["error:", "could not", "cannot", "unable to"])
            || line.starts_with("E: ")
            || has_code(line) && has(line, &["permission denied", "operation not permitted"])
    };
    said.iter().find(named).or(said.last()).map(|line| words::start(line, 300))
}

/// Why an updater that ended well changed nothing. Some report every failure and every skip this way, in a frame that is
/// made of letters where the output is no terminal, and close with `Done`.
pub fn stuck(output: &str) -> Option<String> {
    let bare = |line: String| {
        let line = line.trim_start_matches(|letter: char| !letter.is_alphanumeric());
        let framed = line.strip_prefix(['x', 'o', 'T']).filter(|line| line.starts_with("  "));
        framed.unwrap_or(line).trim().to_string()
    };
    let said: Vec<_> = lines(output).into_iter().map(bare).collect();
    let is_said = |line: &&String| {
        line.contains(char::is_alphanumeric) && !line.trim_end_matches('.').eq_ignore_ascii_case("done")
    };
    let sounds = ["fail", "error", "skipped", "unknown", "denied", "cannot", "could not", "unable"];
    let mut said = said.iter().filter(is_said);
    let last = said.clone().next_back();
    said.rfind(|line| has(line, &sounds) || has_code(line)).or(last).map(|line| words::start(line, 300))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_that_says_why_is_found() {
        let npm = "npm error code EACCES\nnpm error path /usr/lib\nnpm error Error: EACCES: permission denied, mkdir\n\
                   npm error A complete log of this run can be found in: /x";
        let cases = [
            (("Updating", npm), Some("npm error Error: EACCES: permission denied, mkdir")),
            (("Reading lists\nE: Unable to lock\n", ""), Some("E: Unable to lock")),
            (("one\ntwo\n", " \n"), Some("two")),
            (("", ""), None),
        ];
        for ((output, errors), expected) in cases {
            assert_eq!(why(output, errors).as_deref(), expected);
        }
    }

    #[test]
    fn an_updater_that_changed_nothing_says_why() {
        let cases = [
            ("\u{25a0}  Upgrade failed\n\u{2502}\n\u{2514}  Done\n", Some("Upgrade failed")),
            ("x  EBUSY: it is in use\no  exit\nT  Done.\n", Some("EBUSY: it is in use")),
            ("Checking for updates\nAlready up to date.\n", Some("Already up to date.")),
            ("Done\n", None),
        ];
        for (output, expected) in cases {
            assert_eq!(stuck(output).as_deref(), expected);
        }
    }
}
