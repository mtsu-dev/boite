//! What a call is for, and how many lines it read or changed.
//!
//! Most agents do nearly everything in a shell, so the name of a tool says little: what a command line is for is read
//! in the programs it runs.

use api::{
    messages::{Document, Tool, ToolStatus},
    steps::Deed,
};

/// Says it of a call. What its agent told of it stays.
pub fn describe(tool: &mut Tool) {
    let command = ["command", "cmd"].into_iter().find_map(|name| tool.input[name].as_str());
    let (runs, handed) = command.map_or((None, 0), |command| {
        let (most, handed) = line(command);
        (Some(most.unwrap_or(Deed::Command)), handed)
    });
    let deed = tool.deed.or(runs).or_else(|| named(&tool.name)).unwrap_or(Deed::Other);
    // The agent still writes the command.
    if deed == Deed::Command && command.is_none() && tool.status == ToolStatus::Running {
        return;
    }
    let lines = match deed {
        Deed::Search | Deed::Read | Deed::Web => tool.output.as_ref().map(|output| output.lines().count()),
        Deed::Edit => Some(handed + changes(tool)),
        Deed::Command | Deed::Agent | Deed::Other => None,
    };
    (tool.deed, tool.lines) = (Some(deed), lines.and_then(|lines| lines.try_into().ok()));
}

/// By the first word of a name such as `Read`, `read_file`, `mcp__docs__search` or `Edit src/main.rs`.
fn named(name: &str) -> Option<Deed> {
    let own = if name.contains(' ') { name } else { name.rsplit("__").next()?.rsplit('.').next()? };
    Some(match own.split(|letter: char| !letter.is_alphanumeric()).next()?.to_ascii_lowercase().as_str() {
        "read" | "notebookread" | "get" | "list" | "fetch" | "view" | "show" | "skill" => Deed::Read,
        "grep" | "glob" | "ls" | "find" | "search" | "toolsearch" => Deed::Search,
        "webfetch" | "websearch" | "web" => Deed::Web,
        "edit" | "write" | "multiedit" | "notebookedit" | "applypatch" | "apply" => Deed::Edit,
        "bash" | "shell" | "exec" => Deed::Command,
        "agent" | "task" => Deed::Agent,
        _ => return None,
    })
}

/// How many lines an edit takes away and puts in.
fn changes(tool: &Tool) -> usize {
    let shown = tool.documents.iter().map(|document| match document {
        Document::Diff { old_text, new_text, .. } => changed(old_text, new_text),
        Document::Markdown { .. } | Document::Image { .. } => 0,
    });
    let told = tool.input["changes"].as_array().into_iter().flatten().filter_map(|change| change["diff"].as_str());
    // A file that comes or goes is told as it is, any other as what changes in it.
    let told = told.map(|diff| match diff.starts_with("@@") {
        true => diff.lines().filter(|line| line.starts_with(['+', '-'])).count(),
        false => diff.lines().count(),
    });
    shown.chain(told).sum()
}

/// How many lines differ, once those that start and end both texts are left out.
fn changed(old: &str, new: &str) -> usize {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let start = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    let (old, new) = (&old[start..], &new[start..]);
    let end = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
    old.len() + new.len() - 2 * end
}

/// The most that the programs of a command line do, and how many lines it hands to them itself. A line that only says
/// or sets something does nothing.
fn line(text: &str) -> (Option<Deed>, usize) {
    let (programs, handed) = programs(text);
    programs.iter().fold((None, handed), |(most, handed), program| {
        let (deed, more) = program.does();
        (most.max(deed), handed + more)
    })
}

#[derive(Default)]
struct Program {
    words: Vec<String>,
    /// What it says goes to a file.
    writes: bool,
}

impl Program {
    fn does(&self) -> (Option<Deed>, usize) {
        let mut words = self.words.iter().map(String::as_str).skip_while(|word| leads(word));
        let Some(name) = words.next().and_then(|name| name.rsplit('/').next()) else { return (None, 0) };
        let words: Vec<_> = words.collect();
        let option = |letter| {
            let is_short = |word: &&&str| word.starts_with('-') && !word.starts_with("--");
            words.iter().filter(is_short).any(|word| word.contains(letter))
        };
        let deed = match name.to_ascii_lowercase().as_str() {
            "bash" | "sh" | "zsh" if option('c') => {
                return words.iter().find(|word| !word.starts_with('-')).map_or((None, 0), |inner| line(inner));
            }
            "cat" | "echo" | "printf" if self.writes => Deed::Edit,
            "sed" | "perl" if option('i') => Deed::Edit,
            "find" if words.iter().any(|word| matches!(*word, "-delete" | "-exec" | "-execdir")) => Deed::Command,
            "git" => git(&words),
            "gh" => match words[..] {
                ["search", ..] | [_, "view" | "list" | "checks" | "diff" | "status", ..] => Deed::Web,
                _ => Deed::Command,
            },
            "cd" | "set" | "export" | "true" | ":" | "echo" | "printf" | "test" | "[" | "[[" | "sleep" | "read"
            | "for" | "done" | "fi" | "case" | "esac" => return (None, 0),
            "grep" | "egrep" | "rg" | "find" | "fd" | "ls" | "tree" | "select-string" | "get-childitem" => Deed::Search,
            "cat" | "head" | "tail" | "sed" | "awk" | "nl" | "less" | "more" | "wc" | "stat" | "file" | "jq"
            | "cut" | "sort" | "uniq" | "tr" | "column" | "paste" | "tac" | "rev" | "comm" | "diff" | "cmp" | "xxd"
            | "od" | "strings" | "zcat" | "sha256sum" | "md5sum" | "realpath" | "readlink" | "basename" | "dirname"
            | "which" | "type" | "pwd" | "date" | "ps" | "pgrep" | "lsof" | "ss" | "df" | "du" | "free" | "uptime"
            | "id" | "whoami" | "hostname" | "uname" | "nproc" | "journalctl" | "get-content" | "select-object"
            | "where-object" | "sort-object" | "measure-object" => Deed::Read,
            "curl" | "wget" => Deed::Web,
            "tee" | "patch" | "apply_patch" | "rm" | "mv" | "cp" | "mkdir" | "touch" | "ln" | "chmod"
            | "set-content" | "add-content" | "out-file" | "new-item" | "copy-item" | "move-item" | "remove-item" => {
                Deed::Edit
            }
            _ => Deed::Command,
        };
        (Some(deed), 0)
    }
}

/// Whether a word comes before the name of a program: a variable, a word of the shell, a program that runs another one,
/// or an option of it.
fn leads(word: &str) -> bool {
    const LEADS: [&str; 19] = [
        "sudo", "time", "timeout", "nice", "nohup", "env", "stdbuf", "command", "exec", "xargs", "do", "then", "else",
        "elif", "if", "while", "until", "!", "&",
    ];
    let is_variable = word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
    });
    is_variable
        || LEADS.contains(&word)
        || word.starts_with(['-', '{', '}'])
        || word.starts_with(|it: char| it.is_ascii_digit())
}

fn git(words: &[&str]) -> Deed {
    let mut words = words.iter();
    let verb = loop {
        match words.next() {
            Some(&("-C" | "-c")) => drop(words.next()),
            Some(option) if option.starts_with('-') => {}
            verb => break verb.copied().unwrap_or_default(),
        }
    };
    match verb {
        "grep" => Deed::Search,
        "show" | "log" | "diff" | "status" | "blame" | "ls-files" | "ls-tree" | "ls-remote" | "cat-file"
        | "rev-parse" | "rev-list" | "describe" | "merge-base" | "reflog" | "shortlog" | "for-each-ref"
        | "name-rev" => Deed::Read,
        _ => Deed::Command,
    }
}

/// Reads a command line as a shell would, as far as it takes to know its programs.
#[derive(Default)]
struct Reader {
    programs: Vec<Program>,
    program: Program,
    word: String,
    /// The next word is a file: that of what the program says, or another one.
    file: Option<bool>,
}

impl Reader {
    fn end_word(&mut self) {
        let word = std::mem::take(&mut self.word);
        if word.is_empty() {
            return;
        }
        match self.file.take() {
            Some(is_said) => self.program.writes |= is_said && word != "/dev/null",
            None => self.program.words.push(word),
        }
    }

    fn end_program(&mut self) {
        self.end_word();
        self.file = None;
        self.programs.push(std::mem::take(&mut self.program));
    }
}

/// The programs of a command line, and how many lines of text it has for them.
fn programs(text: &str) -> (Vec<Program>, usize) {
    let mut reader = Reader::default();
    let mut letters = text.chars();
    // The words that end the texts which start under this line.
    let (mut ends, mut handed) = (Vec::<String>::new(), 0);
    while let Some(letter) = letters.next() {
        let rest = letters.as_str();
        match letter {
            '\'' => {
                let (quoted, after) = rest.split_once('\'').unwrap_or((rest, ""));
                reader.word.push_str(quoted);
                letters = after.chars();
            }
            '"' => {
                while let Some(letter) = letters.next().filter(|letter| *letter != '"') {
                    let is_kept = letter != '\\' || !letters.as_str().starts_with(['"', '\\', '$', '`']);
                    reader.word.extend(if is_kept { Some(letter) } else { letters.next() });
                }
            }
            '\\' => reader.word.extend(letters.next().filter(|letter| *letter != '\n')),
            '#' if reader.word.is_empty() => letters = rest[rest.find('\n').unwrap_or(rest.len())..].chars(),
            '<' if rest.starts_with('<') && !rest.starts_with("<<") => {
                reader.end_word();
                let rest = rest[1..].trim_start_matches('-').trim_start_matches(' ');
                let (end, after) = rest.split_at(rest.find([' ', '\n', ';', '|', '&', '>', ')']).unwrap_or(rest.len()));
                ends.push(end.replace(['\'', '"', '\\'], ""));
                letters = after.chars();
            }
            '<' => {
                reader.end_word();
                reader.file = Some(false);
                letters = rest.trim_start_matches('<').chars();
            }
            '>' => {
                // `2>` is where its errors go, and `>&1` no file.
                let from = reader.word.parse::<u8>().ok();
                if from.is_some() {
                    reader.word.clear();
                }
                reader.end_word();
                let rest = rest.trim_start_matches('>');
                letters = match rest.strip_prefix('&') {
                    Some(other) => {
                        other.trim_start_matches(|letter: char| letter.is_ascii_digit() || letter == '-').chars()
                    }
                    None => {
                        reader.file = Some(from.is_none_or(|from| from == 1));
                        rest.chars()
                    }
                };
            }
            '&' if rest.starts_with('>') => {}
            '\n' => {
                reader.end_program();
                let mut rest = rest;
                for end in ends.drain(..) {
                    while !rest.is_empty() {
                        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
                        rest = after;
                        if line.trim() == end {
                            break;
                        }
                        handed += 1;
                    }
                }
                letters = rest.chars();
            }
            ';' | '&' | '|' | '(' | ')' | '`' => reader.end_program(),
            letter if letter.is_whitespace() => reader.end_word(),
            letter => reader.word.push(letter),
        }
    }
    reader.end_program();
    (reader.programs, handed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_command_line_is_for_the_most_that_its_programs_do() {
        for (command, deed) in [
            ("cat a.rs | head -5", Deed::Read),
            ("grep -rn 'a; rm b' src", Deed::Search),
            ("cd /x && sed -n '1,9p' a.rs 2>/dev/null; ls", Deed::Read),
            ("sed -i 's/a/b/' a.rs", Deed::Edit),
            ("cat > a.txt <<'END'\nrm -rf x; cargo test\nEND\n", Deed::Edit),
            ("cat > a.txt <<'END' && cargo test\none\nEND\n", Deed::Command),
            ("cat a.txt > /dev/null 2>&1", Deed::Read),
            ("echo \"$(date) && cargo test\" >> log.txt", Deed::Edit),
            ("/bin/bash -lc \"rg -n \\\"fn a\\\" src | sort\"", Deed::Read),
            ("/bin/zsh -lc 'git -C /x log --oneline'", Deed::Read),
            ("git commit -m 'show it'", Deed::Command),
            ("FOO=1 timeout 60 cargo test 2>&1 | tail -5", Deed::Command),
            ("for f in *.rs; do wc -l \"$f\"; done", Deed::Read),
            ("find . -name '*.rs' | xargs -0 grep -l main", Deed::Search),
            ("find . -name '*.o' -delete", Deed::Command),
            ("gh pr view 12 --json title", Deed::Web),
            ("gh pr merge 12", Deed::Command),
            ("# cargo test\nls", Deed::Search),
            ("Get-Content a.txt | Select-Object -First 5", Deed::Read),
            ("echo done", Deed::Command),
            ("", Deed::Command),
        ] {
            let mut tool = Tool { name: "Bash".into(), input: json!({ "command": command }), ..Tool::default() };
            describe(&mut tool);
            assert_eq!(tool.deed, Some(deed), "{command}");
        }
    }

    #[test]
    fn a_name_says_it_when_there_is_no_command() {
        for (name, deed) in [
            ("Read", Deed::Read),
            ("read_file", Deed::Read),
            ("mcp__docs__search", Deed::Search),
            ("github.get_pr_info", Deed::Read),
            ("Edit src/main.rs", Deed::Edit),
            ("WebSearch", Deed::Web),
            ("Task", Deed::Agent),
            ("Sleep", Deed::Other),
        ] {
            let mut tool = Tool { name: name.into(), ..Tool::default() };
            describe(&mut tool);
            assert_eq!(tool.deed, Some(deed), "{name}");
        }
        let mut told = Tool { name: "Sleep".into(), deed: Some(Deed::Read), ..Tool::default() };
        describe(&mut told);
        assert_eq!(told.deed, Some(Deed::Read));
        let mut begun = Tool { name: "Bash".into(), input: json!({}), ..Tool::default() };
        describe(&mut begun);
        assert_eq!(begun.deed, None);
    }

    #[test]
    fn lines_are_those_read_or_changed() {
        let count = |mut tool: Tool| {
            describe(&mut tool);
            tool.lines
        };
        let diff = |old: &str, new: &str| {
            let documents = vec![Document::Diff { path: "a".into(), old_text: old.into(), new_text: new.into() }];
            Tool { name: "Edit".into(), documents, ..Tool::default() }
        };
        let shell = |command: &str| Tool { input: json!({ "command": command }), ..Tool::default() };
        let changes = json!({ "changes": [{ "diff": "@@ -1 +1,2 @@\n-a\n+b\n+c\n d\n" }, { "diff": "new\nfile\n" }] });
        assert_eq!(count(Tool { name: "Read".into(), output: Some("a\nb\n".into()), ..Tool::default() }), Some(2));
        assert_eq!(count(Tool { name: "Read".into(), ..Tool::default() }), None);
        assert_eq!(count(diff("a\nb\nc", "a\nx\ny\nc")), Some(3));
        assert_eq!(count(diff("a\na", "a")), Some(1));
        assert_eq!(count(diff("", "a\nb")), Some(2));
        assert_eq!(count(Tool { name: "ApplyPatch".into(), input: changes, ..Tool::default() }), Some(5));
        assert_eq!(count(shell("cat > a <<EOF\n1\n2\n3\nEOF")), Some(3));
        assert_eq!(count(shell("/bin/bash -lc 'cat > a <<EOF\n1\n2\nEOF'")), Some(2));
        assert_eq!(count(shell("cargo test")), None);
    }
}
