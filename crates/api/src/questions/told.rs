//! What an agent asks, cut in two: the question itself, which is the title of its card and all that a line has room for,
//! and what stands under it, as Markdown. The core keeps the text as it was given: only what is shown is cut. The web
//! interface cuts the same way in `question-text.ts`, and both are held to `question-text.cases.json`.

use std::ops::Range;

/// A line this short is all title.
const TITLE: usize = 160;
/// A sentence longer than this is no title for the rest: the whole text stands as one.
const SENTENCE: usize = 200;
const OPENS: &str = "\"'“‘«„";
/// Words that end with a point and end no sentence.
const SHORT: [&str; 10] = ["m", "mr", "mrs", "dr", "st", "vs", "cf", "ex", "fig", "p"];

#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub head: String,
    pub body: String,
}

/// A step written inside a line: where it begins, and where its words do.
struct Step {
    at: usize,
    text: usize,
}

/// The question alone, for what tells it in a line.
pub fn head(text: &str) -> String {
    cut(text).head
}

pub fn cut(text: &str) -> Told {
    let whole = text.replace("\r\n", "\n").trim().to_string();
    let mut lines = whole.lines();
    let line = lines.next().unwrap_or_default();
    let lines: Vec<&str> = lines.collect();
    if is_fence(line) || line.starts_with('|') {
        return Told { head: whole, body: String::new() };
    }
    let found = steps(line);
    // A mark before them is no title.
    if found.first().is_some_and(|step| line[..step.at].trim_matches(['-', '*', '+', '#', ' ']).is_empty()) {
        // All of it is steps: the first is the title, and keeps its number since the others go on under it.
        let mut listed = listed(line, &found);
        let head = listed.remove(0);
        let under: Vec<&str> = listed.iter().map(String::as_str).chain([""]).chain(lines).collect();
        return Told { head, body: laid(&under) };
    }
    let is_title = !lines.is_empty() || line.chars().count() <= TITLE;
    let end = if is_title { line.len() } else { sentence(line) };
    let end = found.first().map_or(end, |step| end.min(step.at));
    let keeps_number = lines.is_empty() || number(line) != Some(1) || lines.iter().any(|line| number(line) == Some(2));
    let head = bare(&line[..end], keeps_number);
    let under: Vec<&str> = [line[end..].trim()].into_iter().chain(lines).collect();
    Told { head, body: laid(&under) }
}

/// What of a line stands in backticks.
fn coded(line: &str) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (at, _) in line.match_indices('`') {
        match runs.last_mut().filter(|run| run.end == at) {
            Some(run) => run.end += 1,
            None => runs.push(at..at + 1),
        }
    }
    let (mut spans, mut open) = (Vec::new(), 0);
    while let Some(run) = runs.get(open) {
        let close = runs.iter().skip(open + 1).position(|other| other.len() == run.len());
        if let Some(further) = close {
            spans.push(run.start..runs[open + 1 + further].end);
            open += 1 + further;
        }
        open += 1;
    }
    spans
}

/// The steps of a line, "1) ... 2) ...". None when there is only one.
fn steps(line: &str) -> Vec<Step> {
    let code = coded(line);
    let (mut found, mut sign) = (Vec::new(), ' ');
    for (index, mark) in line.char_indices().filter(|(_, letter)| matches!(letter, '.' | ')')) {
        let before = line[..index].trim_end_matches(|letter: char| letter.is_ascii_digit());
        let (at, text) = (before.len(), index + 1);
        let stands = before.chars().next_back().is_none_or(char::is_whitespace)
            && line[text..].starts_with(char::is_whitespace)
            && !code.iter().any(|span| span.contains(&at));
        let Some(number) = line[at..index].parse::<usize>().ok().filter(|_| stands) else { continue };
        // A "1." that nothing followed was no step. One after a word is what the sentence ends with: "I did step 1. Now".
        let ends = mark == '.' && before.trim_end().ends_with(char::is_alphanumeric);
        let is_open = before.matches("**").count() % 2 == 1;
        if number == 1 && found.len() < 2 && !ends && !is_open {
            found.clear();
            sign = mark;
        }
        if number == found.len() + 1 && mark == sign {
            found.push(Step { at, text });
        }
    }
    if found.len() < 2 {
        found.clear();
    }
    found
}

/// Whether the word before a point only looks like the end of a sentence: "1.", "e.g.", "M.".
fn goes_on(before: &str) -> bool {
    let word = before.rsplit(char::is_whitespace).next().unwrap_or_default();
    let word = word.trim_start_matches(|letter: char| !letter.is_alphanumeric()).to_lowercase();
    let is_number = (1..=2).contains(&word.len()) && word.bytes().all(|letter| letter.is_ascii_digit());
    let mut letters = word.split('.').map(|part| part.chars().count() == 1 && part.chars().all(char::is_alphabetic));
    is_number || SHORT.contains(&&*word) || (word.contains('.') && letters.all(|is_one| is_one))
}

/// Where the title of a line ends: its first sentence, or a question soon after.
fn sentence(line: &str) -> usize {
    let code = coded(line);
    let mut first = None;
    for (index, mark) in line.char_indices().filter(|(_, letter)| matches!(letter, '.' | '?' | '!' | ':')) {
        let (said, rest) = line.split_at(index + 1);
        let opens = |next: char| next.is_uppercase() || next.is_numeric() || OPENS.contains(next);
        let begins = rest.starts_with(char::is_whitespace) && rest.trim_start().starts_with(opens);
        // Bold that is still open would lose its end.
        let is_open = said.matches("**").count() % 2 == 1;
        if !begins || is_open || code.iter().any(|span| span.contains(&index)) || mark == '.' && goes_on(&line[..index])
        {
            continue;
        }
        if said.chars().count() > if first.is_some() { TITLE } else { SENTENCE } {
            break;
        }
        first = first.or(Some(said.len()));
        if mark == '?' {
            return said.len();
        }
    }
    first.unwrap_or(line.len())
}

/// The number that a line begins with, as an item of a list.
fn number(line: &str) -> Option<usize> {
    let line = line.trim_start();
    let rest = line.trim_start_matches(|letter: char| letter.is_ascii_digit());
    let digits = &line[..line.len() - rest.len()];
    let is_item = rest.strip_prefix(['.', ')']).is_some_and(|rest| rest.starts_with(char::is_whitespace));
    digits.parse().ok().filter(|_| is_item && !digits.starts_with('0') && digits.len() < 10)
}

/// A line without what makes it a title or an item in Markdown.
fn bare(line: &str, keeps_number: bool) -> String {
    let mut plain = line.trim();
    let title = plain.trim_start_matches('#');
    if (1..=6).contains(&(plain.len() - title.len())) && title.starts_with(char::is_whitespace) {
        plain = title.trim_start();
    }
    if let Some(item) = plain.strip_prefix(['-', '*', '+']).filter(|item| item.starts_with(char::is_whitespace)) {
        plain = item.trim_start();
    }
    if !keeps_number && number(plain) == Some(1) {
        plain = plain.split_once(char::is_whitespace).map_or(plain, |(_, item)| item.trim_start());
    }
    let strong = plain.strip_prefix("**").and_then(|plain| plain.strip_suffix("**"));
    strong.filter(|plain| !plain.is_empty() && !plain.contains("**")).map_or(plain, str::trim).into()
}

/// The steps of a line, each on a line of its own.
fn listed(line: &str, found: &[Step]) -> Vec<String> {
    let ends = found.iter().skip(1).map(|step| step.at).chain([line.len()]);
    let each = found.iter().zip(ends).enumerate();
    each.map(|(index, (step, end))| format!("{}. {}", index + 1, line[step.text..end].trim())).collect()
}

fn is_fence(line: &str) -> bool {
    ["```", "~~~"].iter().any(|fence| line.trim_start().starts_with(fence))
}

/// What stands under the title, its steps as lists.
fn laid(lines: &[&str]) -> String {
    // What is written as a list already keeps its items, whatever is counted in them.
    let is_list = lines.iter().any(|line| number(line) == Some(2));
    let (mut out, mut in_fence): (Vec<String>, _) = (Vec::new(), false);
    for line in lines {
        let fences = is_fence(line);
        in_fence ^= fences;
        let is_kept =
            in_fence || fences || line.trim_start().starts_with(['|', '>', '#']) || is_list && number(line).is_some();
        let found = if is_kept { Vec::new() } else { steps(line) };
        let Some(first) = found.first() else {
            out.push((*line).into());
            continue;
        };
        let before = line[..first.at].trim();
        if !before.is_empty() {
            out.push(before.into());
        }
        out.push(String::new());
        out.extend(listed(line, &found));
        out.push(String::new());
    }
    out.join("\n").trim_start_matches('\n').trim_end().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Case {
        what: String,
        text: String,
        head: String,
        body: String,
    }

    /// The table that the web interface is held to as well.
    #[test]
    fn a_question_is_cut_as_in_the_web_interface() {
        let cases = include_str!("../../../../packages/ui/src/lib/question-text.cases.json");
        for Case { what, text, head, body } in serde_json::from_str::<Vec<Case>>(cases).unwrap() {
            assert_eq!(cut(&text), Told { head, body }, "{what}");
        }
    }
}
