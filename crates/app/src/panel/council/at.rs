//! Who a text names with `@`: a member of the council, by its name or by its handle, as the core reads it.

use api::council::Member;
use std::ops::Range;

/// Where a text names someone, and whom. Only the first one is written to.
pub fn named<'a>(text: &str, members: &'a [Member]) -> Vec<(Range<usize>, &'a Member)> {
    let ats = text.match_indices('@').filter(|(at, _)| !text[..*at].ends_with(is_word));
    ats.filter_map(|(at, _)| {
        let is_at = |member: &'a Member| {
            let long =
                [&member.name, &member.handle].into_iter().filter_map(|name| begins(&text[at + 1..], name.trim()));
            Some((at..at + 1 + long.max()?, member))
        };
        members.iter().find_map(is_at)
    })
    .collect()
}

fn is_word(sign: char) -> bool {
    sign.is_alphanumeric() || sign == '_'
}

/// How much of a text is this name, when it begins with it and the name ends there.
fn begins(text: &str, name: &str) -> Option<usize> {
    let mut rest = text.chars();
    for letter in name.chars() {
        rest.next().filter(|other| other.to_lowercase().eq(letter.to_lowercase()))?;
    }
    let long = text.len() - rest.as_str().len();
    let goes_on = |sign: Option<char>| sign.is_some_and(|sign| is_word(sign) || sign == '-');
    // `@GPT-5.5` is not in `@GPT-5.5.1`, but it may end a sentence.
    let ends = match rest.next() {
        Some('.') => !goes_on(rest.next()),
        next => !goes_on(next),
    };
    (long > 0 && ends).then_some(long)
}

/// What is written after an `@` up to the caret, and where that `@` is, in letters.
pub fn written(text: &str, caret: usize) -> Option<(String, usize)> {
    let letters: Vec<char> = text.chars().take(caret).collect();
    let begun = letters.iter().rposition(|letter| !(is_word(*letter) || matches!(letter, '.' | '-')))?;
    let is_apart = begun == 0 || letters[begun - 1].is_whitespace();
    (letters[begun] == '@' && is_apart).then(|| (letters[begun + 1..].iter().collect(), begun))
}

/// Those whose name or handle begins like this.
pub fn matching<'a>(members: &'a [Member], word: &str) -> Vec<&'a Member> {
    let word = word.to_lowercase();
    let is_like =
        |member: &&Member| [&member.handle, &member.name].iter().any(|name| name.to_lowercase().starts_with(&word));
    members.iter().filter(is_like).collect()
}

/// Puts the handle of a member in the place of the word at the caret. Returns the text and where the caret goes.
pub fn put(text: &str, (begun, caret): (usize, usize), handle: &str) -> (String, usize) {
    let before: String = text.chars().take(begun).collect();
    let after: String = text.chars().skip(caret).skip_while(|letter| !letter.is_whitespace()).collect();
    let named = format!("@{handle} ");
    let after = after.strip_prefix(' ').unwrap_or(&after);
    (format!("{before}{named}{after}"), begun + named.chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    fn members() -> Vec<Member> {
        let one = |id: &str, name: &str, handle: &str| {
            from_value(json!({
                "id": id, "name": name, "handle": handle, "providerId": "echo", "model": "m", "effort": null,
                "threadId": null, "readOnly": "native", "absent": [], "pending": false, "scores": [],
            }))
            .unwrap()
        };
        vec![one("p1", "GPT-5.5", "gpt-5.5"), one("p2", "Claude Opus", "opus"), one("p3", "Élan", "elan")]
    }

    #[test]
    fn a_text_names_a_member_as_the_core_reads_it() {
        let members = members();
        for (text, found) in [
            ("@opus look", vec![("@opus", "p2")]),
            ("to @Claude Opus, then @GPT-5.5.", vec![("@Claude Opus", "p2"), ("@GPT-5.5", "p1")]),
            ("@GPT-5.5.1 and me@opus and @opus-mini", vec![]),
            ("(@ÉLAN)", vec![("@ÉLAN", "p3")]),
            ("@", vec![]),
        ] {
            let said = named(text, &members);
            let said: Vec<_> = said.into_iter().map(|(at, member)| (&text[at], &*member.id)).collect();
            assert_eq!(said, found, "{text}");
        }
    }

    #[test]
    fn the_word_at_the_caret_becomes_a_handle() {
        assert_eq!(written("é @cl", 5), Some(("cl".into(), 2)));
        assert_eq!(written("me@cl", 5), None, "an address is no name");
        assert_eq!(written("@cl now", 7), None);
        assert_eq!(put("é @clau now", (2, 5), "opus"), ("é @opus now".into(), 8));
        assert_eq!(put("@", (0, 1), "opus"), ("@opus ".into(), 6));
        let members = members();
        let names = |word| matching(&members, word).iter().map(|member| &*member.id).collect::<Vec<_>>();
        assert_eq!((names("CLAUDE"), names("e"), names("").len()), (vec!["p2"], vec!["p3"], 3));
    }
}
