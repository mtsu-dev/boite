//! What an agent wrote, as one line of a notification: no markup, cut at a word.

use crate::words;

/// About two lines on a locked phone.
const LONGEST: usize = 140;
/// Nothing after this much is read.
const SOURCE: usize = 4000;
const STOPS: [char; 6] = ['.', '!', '?', ':', ';', '\u{2026}'];

pub fn excerpt(markdown: &str) -> String {
    let source = words::start(markdown, SOURCE);
    let mut plain = String::new();
    let mut apart = false;
    for line in unfence(&source).lines() {
        let (starts, line) = unmark(line);
        let rule = line.contains('-') && line.chars().all(|c| c.is_whitespace() || "|:-".contains(c));
        let line = if rule { String::new() } else { spans(line) };
        let mut words = line.split_whitespace().peekable();
        apart |= starts || words.peek().is_none() && !rule;
        if words.peek().is_some() {
            if !plain.is_empty() {
                plain.push_str(if apart && !plain.ends_with(STOPS) { " · " } else { " " });
            }
            plain.push_str(&words.collect::<Vec<_>>().join(" "));
            apart = false;
        }
    }
    cut(plain)
}

fn cut(plain: String) -> String {
    let Some((end, _)) = plain.char_indices().nth(LONGEST) else { return plain };
    let short = &plain[..end];
    // One very long word is cut where it is.
    let short =
        short.rsplit_once(' ').map(|(words, _)| words).filter(|words| words.len() * 5 > end * 3).unwrap_or(short);
    format!("{}...", short.trim_end_matches(|c: char| c.is_whitespace() || ",;:.-".contains(c)))
}

/// Blocks of code become what is in them. One called `decisions` is a note under the answer, and is left out.
fn unfence(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some((before, block)) = rest.split_once("```")
        && let Some((name, block)) = block.split_once('\n')
    {
        let (inside, after) = block.split_once("```").unwrap_or((block, ""));
        let inside = if name.trim_matches('`').trim().eq_ignore_ascii_case("decisions") { "" } else { inside };
        plain += &format!("{before} {inside} ");
        rest = after.trim_start_matches('`');
    }
    plain + rest
}

/// A line without the mark of a title, a quote or an item, and whether it had one: then it does not go on with the
/// line before.
fn unmark(line: &str) -> (bool, &str) {
    let text = line.trim_start();
    let number = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let hashes = text.trim_start_matches('#');
    let after = if hashes.len() < text.len() {
        Some(hashes)
    } else if number.len() < text.len() {
        number.strip_prefix(['.', ')'])
    } else {
        text.strip_prefix(['-', '*', '+'])
    };
    let after = after.filter(|after| after.starts_with(char::is_whitespace)).or(text.strip_prefix('>'));
    after.map_or((false, line), |after| (true, after))
}

/// The words of a line: of a link its text, of a tag nothing, of emphasis what it was put on.
fn spans(line: &str) -> String {
    let mut plain = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(['<', '[', '!', '`', '|']) {
        let (before, from) = rest.split_at(at);
        plain += before;
        let label = from.trim_start_matches('!').strip_prefix('[').and_then(|label| label.split_once("]("));
        let (words, after) = if let Some((label, target)) = label.filter(|(label, _)| !label.contains(']'))
            && let Some((_, after)) = target.split_once(')')
        {
            (label, after)
        } else if let Some((tag, after)) = from.strip_prefix('<').and_then(|tag| tag.split_once('>'))
            && !tag.is_empty()
        {
            (" ", after)
        } else {
            let (mark, after) = from.split_at(1);
            (
                if mark == "`" {
                    ""
                } else if mark == "|" {
                    " "
                } else {
                    mark
                },
                after,
            )
        };
        plain += words;
        rest = after;
    }
    plain += rest;
    ["**", "__", "~~", "*", "_"].into_iter().fold(plain, |plain, mark| bare(&plain, mark))
}

/// Takes a mark off the words between two of it. A lone one, or one inside a word, is only a character.
fn bare(text: &str, mark: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(mark) {
        plain += before;
        rest = after;
        let opens = mark.len() > 1 || plain.is_empty() || plain.ends_with([' ', '(']);
        let closes = |(at, _): &(usize, &str)| {
            let next = after[at + mark.len()..].chars().next();
            let ends = mark.len() > 1 || next.is_none_or(|next| next.is_whitespace() || ").,;:!?".contains(next));
            *at > 0 && ends && !after[..*at].ends_with(' ')
        };
        match after.match_indices(mark).find(closes).filter(|_| opens && !after.starts_with(' ')) {
            Some((end, _)) => {
                plain += &after[..end];
                rest = &after[end + mark.len()..];
            }
            None => plain += mark,
        }
    }
    plain + rest
}

#[cfg(test)]
mod tests {
    use super::excerpt;

    #[test]
    fn a_reply_becomes_one_line_of_plain_words() {
        let cases = [
            ("Done.\n\nAll **12** tests pass.", "Done. All 12 tests pass."),
            ("# Result\n- one\n- two\n3. three", "Result · one · two · three"),
            ("Same\nparagraph", "Same paragraph"),
            ("See [the *file*](https://a.b/c) and ![logo](x.png).", "See the file and logo."),
            ("Run `cargo test` <b>now</b>", "Run cargo test now"),
            ("```rust\nlet a = 1;\n```\nthen", "let a = 1; then"),
            ("Kept it.\n```decisions\n- took the short way\n```", "Kept it."),
            ("| a | b |\n|---|:-:|\n| 1 | 2 |", "a b 1 2"),
            ("> quoted\n\n~~old~~ (*new*) 2 * 3 snake_case_name", "quoted · old (new) 2 * 3 snake_case_name"),
            ("a < b, [x] and |", "a < b, [x] and"),
            ("  \n\n", ""),
        ];
        for (markdown, plain) in cases {
            assert_eq!(excerpt(markdown), plain, "{markdown:?}");
        }
        assert_eq!(excerpt(&"four ".repeat(40)), format!("{}...", "four ".repeat(28).trim_end()));
        assert_eq!(excerpt(&"é".repeat(200)), format!("{}...", "é".repeat(140)));
    }
}
