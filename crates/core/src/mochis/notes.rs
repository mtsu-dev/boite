//! Where a line goes in a file of notes: in place of one that starts so, under a heading, or at the end.

use crate::error::{Result, refuse};
use api::notebooks::Placement;
use std::{collections::HashMap, path::Path};

/// The lines a refusal shows of those that start the same.
const SHOWN: usize = 10;

/// The level and the title of a heading.
pub fn heading(line: &str) -> Option<(usize, &str)> {
    let title = line.trim_start_matches('#');
    let level = line.len() - title.len();
    let is_one = (1..=6).contains(&level) && title.starts_with(char::is_whitespace);
    is_one.then(|| (level, title.trim_end_matches(|letter: char| letter == '#' || letter.is_whitespace()).trim_start()))
}

/// What a line says, without its bullet and its date.
fn words(line: &str) -> &str {
    let line = line.trim_start();
    let line = line.strip_prefix(['-', '*', '+']).filter(|rest| rest.starts_with(' ')).unwrap_or(line).trim_start();
    let is_dated = line.len() > 10
        && line.bytes().take(10).enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if is_dated { line[10..].trim_start_matches(':').trim_start() } else { line }
}

/// The file with one more line. `reader` is the command that shows it to its agent.
pub fn placed(notes: &str, line: &str, place: &Placement, file: &str, reader: &str) -> Result<String> {
    let mut lines: Vec<&str> = notes.lines().collect();
    let mut at = lines.len();
    if let Some(start) = &place.replace {
        at = starting(&lines, start.trim(), file, reader)?;
        lines.remove(at);
    }
    if let Some(section) = &place.section {
        let title = section.trim().trim_start_matches('#').trim();
        if title.is_empty() {
            refuse!("--section needs the title of a heading");
        }
        at = end_of(&lines, title).unwrap_or(lines.len());
    }
    lines.insert(at, line);
    Ok(lines.join("\n") + "\n")
}

/// The one line that starts so.
fn starting(lines: &[&str], start: &str, file: &str, reader: &str) -> Result<usize> {
    if start.is_empty() {
        refuse!("--replace needs the start of the line to replace");
    }
    let is_it = |line: &str| {
        heading(line).is_none() && (line.trim_start().starts_with(start) || words(line).starts_with(start))
    };
    let found: Vec<usize> = (0..lines.len()).filter(|index| is_it(lines[*index])).collect();
    match found[..] {
        [one] => Ok(one),
        [] => refuse!("no line of {file} starts with {start:?}; nothing was written ({reader} reads the file)"),
        _ => {
            let cited = found.iter().take(SHOWN).map(|index| {
                let line: String = lines[*index].chars().take(200).collect();
                format!("\n  {line:?}")
            });
            let cited: String = cited.collect();
            let more = found.len().saturating_sub(SHOWN);
            let more = if more > 0 { format!("\n  and {more} more") } else { String::new() };
            refuse!(
                "{} lines of {file} start with {start:?}; nothing was written. Give more of the start of the one to replace:{cited}{more}",
                found.len()
            )
        }
    }
}

/// Where the next line under a heading goes: after its last one, before the blank lines that follow.
fn end_of(lines: &[&str], title: &str) -> Option<usize> {
    let is_it = |line: &&str| heading(line).is_some_and(|(_, found)| found.to_lowercase() == title.to_lowercase());
    let head = lines.iter().position(is_it)?;
    let (level, _) = heading(lines[head])?;
    let rest = &lines[head + 1..];
    let long =
        rest.iter().position(|line| heading(line).is_some_and(|(other, _)| other <= level)).unwrap_or(rest.len());
    let full = rest[..long].iter().rposition(|line| !line.trim().is_empty()).map_or(0, |last| last + 1);
    Some(head + 1 + full)
}

/// What a session that knew the notes is told: the lines that are gone and those that are new, blank ones aside. A line
/// that only moved is neither. Empty when nothing changed.
pub fn changes(path: &Path, before: &str, after: &str) -> String {
    let mut left: HashMap<&str, usize> = HashMap::new();
    for line in before.lines().filter(|line| !line.trim().is_empty()) {
        *left.entry(line).or_default() += 1;
    }
    // Each run of new lines, under the heading it is under.
    let mut added: Vec<(Option<&str>, Vec<&str>)> = vec![];
    let mut under = None;
    for line in after.lines().filter(|line| !line.trim().is_empty()) {
        match left.get_mut(line) {
            Some(count @ 1..) => *count -= 1,
            _ => match added.last_mut() {
                Some((section, lines)) if *section == under => lines.push(line),
                _ => added.push((under, vec![line])),
            },
        }
        if heading(line).is_some() {
            under = Some(line.trim());
        }
    }
    let mut removed = vec![];
    for line in before.lines() {
        if let Some(count @ 1..) = left.get_mut(line) {
            removed.push(line);
            *count -= 1;
        }
    }
    if removed.is_empty() && added.is_empty() {
        return String::new();
    }
    let mut text = format!("Boite: your memory changed since this session last read it ({}).", path.display());
    if !removed.is_empty() {
        text += &format!("\n\nLines removed:\n{}", removed.join("\n"));
    }
    for (section, lines) in added {
        let place = section.map_or("at the top".into(), |heading| format!("under {heading}"));
        text += &format!("\n\nLines added {place}:\n{}", lines.join("\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(replace: Option<&str>, section: Option<&str>) -> Placement {
        Placement { replace: replace.map(Into::into), section: section.map(Into::into) }
    }

    #[test]
    fn a_line_goes_where_it_was_asked() {
        let notes = "# Map\n- 2026-01-02 The key is in the safe\n\n## Paths\n- logs: /var/log\n\n# Other\n- one\n";
        let cases = [
            (
                at(None, None),
                "# Map\n- 2026-01-02 The key is in the safe\n\n## Paths\n- logs: /var/log\n\n# Other\n- one\n- new\n",
            ),
            (
                at(None, Some("## paths")),
                "# Map\n- 2026-01-02 The key is in the safe\n\n## Paths\n- logs: /var/log\n- new\n\n# Other\n- one\n",
            ),
            (
                at(None, Some("Map")),
                "# Map\n- 2026-01-02 The key is in the safe\n\n## Paths\n- logs: /var/log\n- new\n\n# Other\n- one\n",
            ),
            (at(Some("The key"), None), "# Map\n- new\n\n## Paths\n- logs: /var/log\n\n# Other\n- one\n"),
            (at(Some("The key"), Some("Other")), "# Map\n\n## Paths\n- logs: /var/log\n\n# Other\n- one\n- new\n"),
            (
                at(None, Some("Nowhere")),
                "# Map\n- 2026-01-02 The key is in the safe\n\n## Paths\n- logs: /var/log\n\n# Other\n- one\n- new\n",
            ),
        ];
        for (place, expected) in cases {
            assert_eq!(
                placed(notes, "- new", &place, "MEMORY.md", "boite mochi memory").unwrap(),
                expected,
                "{place:?}"
            );
        }
        assert_eq!(placed("", "- new", &at(None, None), "MEMORY.md", "").unwrap(), "- new\n");
    }

    #[test]
    fn a_start_that_names_no_line_or_several_writes_nothing() {
        for start in ["Nothing", "- a", "Map", " "] {
            assert!(
                placed("# Map\n- a b\n- a c\n", "- new", &at(Some(start), None), "MEMORY.md", "").is_err(),
                "{start:?}"
            );
        }
    }

    #[test]
    fn a_session_is_told_which_lines_changed() {
        let changed = |before, after| changes(Path::new("/m"), before, after);
        let head = "Boite: your memory changed since this session last read it (/m).";
        assert_eq!(changed("a\n\nb\n", "b\na\n"), "", "lines that moved");
        assert_eq!(
            changed("# T\na\nb\n", "# T\na\nc\n"),
            format!("{head}\n\nLines removed:\nb\n\nLines added under # T:\nc")
        );
        assert_eq!(
            changed("", "x\n# T\ny\n"),
            format!("{head}\n\nLines added at the top:\nx\n# T\n\nLines added under # T:\ny")
        );
        assert_eq!(changed("a\na\n", "a\n"), format!("{head}\n\nLines removed:\na"));
    }
}
