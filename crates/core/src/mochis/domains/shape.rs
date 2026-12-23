//! The notebook of a domain as text: what a person reads and writes of it, and what stays as it is.

use crate::mochis::notebooks::LONGEST;

pub const NONE: &str = "(none written)";
const ROLE: &str = "## Role";
const INSTRUCTIONS: &str = "## Instructions";
const RULES: &str = "## Brain rules";
const MEMORY: &str = "## Memory";

/// A text over as many notebooks as it takes, line by line, each under its heading. None when there is no heading for
/// one more.
pub fn over(body: &str, heading: impl Fn(usize) -> Option<String>) -> Option<Vec<String>> {
    let (mut done, mut now, mut room): (Vec<String>, Option<String>, _) = (vec![], None, 0);
    for line in body.split('\n') {
        let mut rest = line;
        loop {
            let long = rest.chars().count();
            if let Some(text) = &mut now {
                if long < room {
                    *text = std::mem::take(text) + "\n" + rest;
                    room -= long + 1;
                    break;
                }
                done.push(under(&heading(done.len())?, now.take().as_deref().unwrap_or_default()));
            }
            room = room_under(&heading(done.len())?);
            if long <= room {
                (now, room) = (Some(rest.into()), room - long);
                break;
            }
            // A line that is longer than a notebook is cut.
            let (piece, more) = rest.split_at(rest.char_indices().nth(room).map_or(rest.len(), |(at, _)| at));
            done.push(under(&heading(done.len())?, piece));
            rest = more;
        }
    }
    if let Some(text) = now {
        done.push(under(&heading(done.len())?, &text));
    }
    Some(done)
}

pub fn room_under(heading: &str) -> usize {
    LONGEST - if heading.is_empty() { 1 } else { heading.chars().count() + 3 }
}

pub fn under(heading: &str, body: &str) -> String {
    if heading.is_empty() { format!("{body}\n") } else { format!("{heading}\n\n{body}\n") }
}

/// A notebook parted in its heading and what is under it.
pub fn parted(text: &str) -> (&str, &str) {
    let heading = text.lines().next().filter(|line| line.starts_with("# ")).unwrap_or_default();
    let rest = &text[heading.len()..];
    let gap = if heading.is_empty() { "" } else { "\n" };
    let rest = rest.strip_prefix(gap).unwrap_or(rest);
    let rest = rest.strip_prefix(gap).unwrap_or(rest);
    (heading, rest.strip_suffix('\n').unwrap_or(rest))
}

/// What a card shows of a notebook, and the lines around that.
pub struct Sections<'a> {
    before: Vec<&'a str>,
    pub role: String,
    pub instructions: String,
    pub rules: Option<String>,
    /// What the rules begin with, which is not theirs.
    first: Option<&'a str>,
    after: Vec<&'a str>,
}

impl<'a> Sections<'a> {
    /// None when its headings are not those it was made with, or can be read in two ways.
    pub fn of(body: &'a str) -> Option<Self> {
        let lines: Vec<_> = body.split('\n').collect();
        let role = lines.iter().position(|line| line.trim_end() == ROLE)?;
        let instructions = role + 1 + lines[role + 1..].iter().position(|line| line.trim_end() == INSTRUCTIONS)?;
        let after = |heading: &str| {
            let is_it = |at: &usize| *at > instructions && lines[*at].trim_end() == heading;
            (0..lines.len()).filter(is_it).collect::<Vec<_>>()
        };
        let (rules, memory) = (after(RULES), after(MEMORY));
        let ([memory], true) = (&memory[..], rules.len() < 2 && rules.first() < memory.first()) else { return None };
        let mut section = inner(&lines[rules.first().map_or(*memory, |at| at + 1)..*memory]);
        let is_first = |line: &&&str| {
            line.ends_with("'s own rules from its AGENTS.md, whole: follow them when you act in this domain.")
        };
        let first = section.first().filter(is_first).copied();
        if first.is_some() {
            section = inner(&section[1..]);
        }
        Some(Self {
            role: written(&lines[role + 1..instructions]),
            instructions: written(&lines[instructions + 1..*rules.first().unwrap_or(memory)]),
            rules: (!rules.is_empty()).then(|| written(section)),
            first,
            before: lines[..role].to_vec(),
            after: lines[*memory..].to_vec(),
        })
    }

    /// The text with other words in them.
    pub fn with(&self, role: &str, instructions: &str, rules: Option<&str>) -> String {
        let block = |text: &str| {
            let text = inner(&text.split('\n').collect::<Vec<_>>()).join("\n").trim_end().to_string();
            if text.is_empty() { NONE.into() } else { text }
        };
        let mut lines: Vec<String> = self.before.iter().map(|line| line.to_string()).collect();
        let mut add = |text: String| lines.extend([text, String::new()]);
        add(ROLE.into());
        add(block(role));
        add(INSTRUCTIONS.into());
        add(block(instructions));
        if let Some(before) = &self.rules {
            add(RULES.into());
            self.first.iter().for_each(|first| add(first.to_string()));
            add(block(rules.unwrap_or(before)));
        }
        lines.extend(self.after.iter().map(|line| line.to_string()));
        lines.join("\n")
    }
}

/// Lines without the empty ones around them.
fn inner<'a, 'b>(lines: &'b [&'a str]) -> &'b [&'a str] {
    let is_said = |line: &&str| !line.trim().is_empty();
    let first = lines.iter().position(is_said).unwrap_or(lines.len());
    &lines[first..lines.iter().rposition(is_said).map_or(first, |last| last + 1)]
}

fn written(lines: &[&str]) -> String {
    let text = inner(lines).join("\n");
    let text = text.trim_end();
    if text == NONE { String::new() } else { text.into() }
}

/// The line of a text that would be read as the end of its section.
pub fn ending(field: &str, text: &str) -> Option<String> {
    let ends = |line: &&str| {
        let line = line.trim_end();
        [RULES, MEMORY].contains(&line) || field == "role" && line == INSTRUCTIONS
    };
    text.lines().find(ends).map(|line| line.trim_end().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_goes_over_several_notebooks_and_comes_back() {
        let line = "a".repeat(9_999);
        let body = [&line[..], &line, &line, &line, &"b".repeat(70_000), "end"].join("\n");
        let heading = |at: usize| Some(format!("# x-{at}: domain of X"));
        let parts = over(&body, heading).unwrap();
        assert!(parts.iter().all(|part| part.chars().count() <= LONGEST));
        assert_eq!(
            parts.iter().map(|part| parted(part).1).collect::<String>().replace('\n', ""),
            body.replace('\n', "")
        );
        assert!(over(&body, |at| heading(at).filter(|_| at < parts.len() - 1)).is_none());
    }

    #[test]
    fn a_card_changes_its_sections_and_nothing_else() {
        let body = "Ops was merged.\n\n## Role\n\n(none written)\n\n## Instructions\n\nRun it.\n## Tests\nTwice.\n\n## Memory\n\nM\n\n## Role\n";
        let sections = Sections::of(body).unwrap();
        assert_eq!((sections.role.as_str(), sections.instructions.as_str()), ("", "Run it.\n## Tests\nTwice."));
        assert_eq!(sections.with("", &sections.instructions, None), body);
        assert_eq!(
            Sections::of(&sections.with("Deploys", "\n", None)).map(|sections| (sections.role, sections.instructions)),
            Some(("Deploys".into(), String::new()))
        );
        for wrong in
            ["## Role\n## Memory", "## Role\n## Instructions\n## Memory\n## Memory", "## Role\n## Instructions"]
        {
            assert!(Sections::of(wrong).is_none(), "{wrong:?}");
        }
    }
}
