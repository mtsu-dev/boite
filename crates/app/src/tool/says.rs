//! What a call does while it runs and did once it is over, in a sentence: `Running git status`, `Read app.ts`.

use super::{command, deed, subject};
use crate::{runs::file, texts::Text, words::Words};
use api::{messages::Tool, steps::Deed};

/// Shells that run what they are given, and what comes before it.
const SHELLS: [(&[&str], &[&str]); 3] =
    [(&["pwsh", "powershell"], &["-c", "-command"]), (&["cmd"], &["/c"]), (&["bash", "sh", "zsh"], &["-c", "-lc"])];
/// They go somewhere or set something: what runs comes after.
const BEFORE: [&str; 6] = ["cd", "set-location", "pushd", "sl", "export", "set"];
/// How much of what an agent says a command is for.
const MOST: usize = 160;

/// Whether the own name of a tool, without that of who serves it, starts so.
fn is(call: &Tool, name: &str) -> bool {
    call.name.rsplit("__").next().is_some_and(|own| own.to_ascii_lowercase().starts_with(name))
}

/// While it runs, once it is over, and when nothing says what it is about.
fn forms(call: &Tool) -> [Text; 3] {
    match deed(call) {
        Deed::Command => [
            Text("Running {}", "Exécute {}"),
            Text("Ran {}", "A exécuté {}"),
            Text("Running a command", "Exécute une commande"),
        ],
        Deed::Read => {
            [Text("Reading {}", "Lit {}"), Text("Read {}", "A lu {}"), Text("Read a file", "A lu un fichier")]
        }
        Deed::Edit if is(call, "write") => {
            [Text("Writing {}", "Écrit {}"), Text("Wrote {}", "A écrit {}"), Text("Wrote a file", "A écrit un fichier")]
        }
        Deed::Edit => [
            Text("Editing {}", "Modifie {}"),
            Text("Edited {}", "A modifié {}"),
            Text("Edited a file", "A modifié un fichier"),
        ],
        Deed::Search => [
            Text("Searching {}", "Cherche {}"),
            Text("Searched {}", "A cherché {}"),
            Text("Searched the code", "A cherché dans le code"),
        ],
        Deed::Web if searches_web(call) => [
            Text("Searching the web for {}", "Cherche sur le web {}"),
            Text("Searched the web for {}", "A cherché sur le web {}"),
            Text("Searched the web", "A cherché sur le web"),
        ],
        Deed::Web => [
            Text("Fetching {}", "Récupère {}"),
            Text("Fetched {}", "A récupéré {}"),
            Text("Fetched a page", "A récupéré une page"),
        ],
        Deed::Agent => [
            Text("Delegating {}", "Délègue {}"),
            Text("Delegated {}", "A délégué {}"),
            Text("Delegated a task", "A délégué une tâche"),
        ],
        Deed::Other => [
            Text("Running {}", "Utilise {}"),
            Text("Used {}", "A utilisé {}"),
            Text("Used a tool", "A utilisé un outil"),
        ],
    }
}

/// The machine of the page it is about.
fn page(call: &Tool) -> Option<&str> {
    let url = call.input.get("url")?.as_str()?;
    Some(url.split("://").nth(1).and_then(|rest| rest.split(['/', '?', '#']).next()).unwrap_or(url))
}

/// Whether the call is a search on the web, and not a page that is read.
pub fn searches_web(call: &Tool) -> bool {
    deed(call) == Deed::Web && page(call).is_none() && !is(call, "webfetch")
}

/// The sentence of a call. A command is told by what its agent says it is for, else by its program.
pub fn says(words: &Words, call: &Tool, over: bool) -> String {
    let about = match deed(call) {
        Deed::Command => {
            if let Some(why) = is_for(call).filter(|_| !over) {
                return why;
            }
            program(command(call).unwrap_or_default())
        }
        Deed::Read | Deed::Edit => subject(call).map(file).unwrap_or_default().into(),
        Deed::Web => page(call).or_else(|| subject(call)).unwrap_or_default().into(),
        Deed::Search => subject(call).unwrap_or_default().into(),
        Deed::Agent => call
            .input
            .get("description")
            .or_else(|| call.input.get("prompt"))
            .and_then(|about| about.as_str()?.lines().next())
            .unwrap_or_default()
            .into(),
        Deed::Other => call.name.clone(),
    };
    let [does, did, bare] = forms(call);
    match about.trim() {
        "" => words.say(bare).into(),
        about => words.fill(if over { did } else { does }, about),
    }
}

/// What the agent said a command is for, in a line.
pub fn is_for(call: &Tool) -> Option<String> {
    if deed(call) != Deed::Command {
        return None;
    }
    let why = call.input.get("description")?.as_str()?.trim().lines().next()?.trim();
    (!why.is_empty()).then(|| why.chars().take(MOST).collect())
}

/// The first word, whose quotes are taken off, and what follows.
fn first(line: &str) -> (&str, &str) {
    let line = line.trim();
    let quoted = line.strip_prefix(['"', '\'']).and_then(|rest| rest.split_once(line.chars().next()?));
    let (word, rest) = quoted.or_else(|| line.split_once(char::is_whitespace)).unwrap_or((line, ""));
    (word, rest.trim())
}

/// `C:\Tools\pwsh.exe` is `pwsh`.
fn base(path: &str) -> &str {
    let name = file(path);
    let end = [".exe", ".cmd", ".bat", ".ps1"].into_iter().find(|end| {
        name.len() > end.len() && name.get(name.len() - end.len()..).is_some_and(|last| last.eq_ignore_ascii_case(end))
    });
    &name[..name.len() - end.map_or(0, str::len)]
}

/// What a shell was asked to run, however many of them stand in one another.
fn inner(line: &str) -> &str {
    let mut line = line.trim();
    for _ in 0..2 {
        let (shell, mut rest) = first(line);
        let shell = base(shell).to_ascii_lowercase();
        let Some((_, flags)) = SHELLS.iter().find(|(names, _)| names.contains(&&*shell)) else { break };
        // Flags of its own may come before the one that hands it the command.
        let given = loop {
            let (flag, after) = first(rest);
            if flags.contains(&&*flag.to_ascii_lowercase()) {
                break after;
            }
            if after.is_empty() || !flag.starts_with(['-', '/']) {
                return line;
            }
            rest = after;
        };
        let bare = ['"', '\''].iter().find_map(|quote| given.strip_prefix(*quote)?.strip_suffix(*quote));
        // Quotes that never close: the command still comes.
        if bare.is_none() && given.starts_with(['"', '\'']) {
            break;
        }
        line = bare.unwrap_or(given).trim();
    }
    line
}

/// The program a command runs, with the words that say what it does: `git status` of `cd src && git status --short`.
fn program(line: &str) -> String {
    let sets =
        |word: &str| word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && !name.contains(['-', '/']));
    let act = |part: &str| {
        let mut rest = part.trim().trim_start_matches("& ").to_owned();
        while sets(first(&rest).0) {
            rest = first(&rest).1.to_owned();
        }
        rest
    };
    let all: Vec<_> = inner(line).split(['\n', ';', '|', '&']).map(act).filter(|act| !act.is_empty()).collect();
    let goes = |act: &&String| !BEFORE.contains(&&*first(act).0.to_ascii_lowercase());
    let Some(act) = all.iter().find(goes).or_else(|| all.first()) else { return String::new() };
    let (name, rest) = first(act);
    let is_verb = |word: &&str| {
        word.starts_with(|letter: char| letter.is_ascii_lowercase())
            && word.chars().all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-')
    };
    let verbs = rest.split_whitespace().take_while(is_verb).take(2);
    [base(name)].into_iter().chain(verbs).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::messages::ToolStatus;
    use serde_json::{Value, json};

    fn call(name: &str, input: Value) -> Tool {
        Tool { name: name.into(), input, status: ToolStatus::Running, ..Tool::default() }
    }

    #[test]
    fn a_command_that_is_still_written_is_a_command_already() {
        let (english, french) = (Words::of("en"), Words::of("fr"));
        let written = call("Bash", json!({}));
        assert_eq!(deed(&written), Deed::Command, "its terminal, and not the wrench of a tool nobody knows");
        assert_eq!(says(english, &written, false), "Running a command");
        assert_eq!(says(french, &written, false), "Exécute une commande");
    }

    #[test]
    fn a_command_at_work_says_what_it_is_for_else_its_program() {
        let says = |input| says(Words::of("en"), &call("Bash", input), false);
        assert_eq!(says(json!({ "command": "ls -l", "description": "Lists the files\nof here" })), "Lists the files");
        for (line, program) in [
            ("cd web && CI=1 git status --short", "git status"),
            ("boite threads send thr_1 'redo it'", "boite threads send"),
            (r#""C:\Tools\pwsh.exe" -NoProfile -Command 'git diff'"#, "git diff"),
            ("bash -lc 'cargo test'", "cargo test"),
            ("/usr/bin/make -j4", "make"),
            ("cd web", "cd web"),
        ] {
            assert_eq!(says(json!({ "command": line })), format!("Running {program}"), "{line}");
        }
    }

    #[test]
    fn each_kind_of_tool_has_its_words() {
        let words = Words::of("en");
        for (name, input, does, did) in [
            ("Write", json!({ "file_path": "src/a.rs" }), "Writing a.rs", "Wrote a.rs"),
            ("Edit", json!({ "file_path": "src/a.rs" }), "Editing a.rs", "Edited a.rs"),
            ("Read", json!({ "file_path": "src/a.rs" }), "Reading a.rs", "Read a.rs"),
            ("Grep", json!({ "pattern": "fn main" }), "Searching fn main", "Searched fn main"),
            ("WebFetch", json!({ "url": "https://example.org/a?b" }), "Fetching example.org", "Fetched example.org"),
            ("WebSearch", json!({ "query": "egui" }), "Searching the web for egui", "Searched the web for egui"),
            ("Agent", json!({ "description": "Count", "prompt": "All" }), "Delegating Count", "Delegated Count"),
            ("mcp__x__weigh", json!({ "a": 1 }), "Running mcp__x__weigh", "Used mcp__x__weigh"),
        ] {
            let call = call(name, input);
            assert_eq!([says(words, &call, false), says(words, &call, true)], [does, did], "{name}");
        }
    }
}
