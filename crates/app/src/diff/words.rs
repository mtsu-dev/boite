//! The words that changed inside a changed line: the line that went and the one that came in its place are compared word
//! by word, and each has the parts that differ.

use std::ops::Range;

/// Past these a line is compared as a whole.
const SIGNS: usize = 400;
const WORDS: usize = 160;
/// Below this share of what stays, in percent, the line was written anew, and most of it would be marked.
const KEPT: usize = 40;

pub type Marks = Vec<Range<usize>>;

/// What differs in each of two lines. Nothing when they share too little, or when nothing does.
pub fn changed(before: &str, after: &str) -> Option<[Marks; 2]> {
    if before == after || before.len().max(after.len()) > SIGNS {
        return None;
    }
    let (a, b) = (words(before), words(after));
    if a.len().max(b.len()) > WORDS {
        return None;
    }
    let wide = b.len() + 1;
    let mut shared = vec![0_u16; (a.len() + 1) * wide];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let (down, right) = (shared[(i + 1) * wide + j], shared[i * wide + j + 1]);
            shared[i * wide + j] = if a[i] == b[j] { shared[(i + 1) * wide + j + 1] + 1 } else { down.max(right) };
        }
    }
    let (mut stays, mut kept) = ([vec![false; a.len()], vec![false; b.len()]], 0);
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            (stays[0][i], stays[1][j]) = (true, true);
            kept += solid(a[i]);
            (i, j) = (i + 1, j + 1);
        } else if shared[(i + 1) * wide + j] >= shared[i * wide + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let all = solid(before).max(solid(after));
    (kept * 100 >= all * KEPT && all > 0).then(|| [marks(&a, &stays[0]), marks(&b, &stays[1])])
}

fn solid(text: &str) -> usize {
    text.chars().filter(|sign| !sign.is_whitespace()).count()
}

fn words(line: &str) -> Vec<&str> {
    let kind = |sign: char| match sign {
        _ if sign.is_alphanumeric() || sign == '_' => 0,
        _ if sign.is_whitespace() => 1,
        _ => 2,
    };
    let (mut words, mut start, mut last) = (Vec::new(), 0, None);
    for (at, sign) in line.char_indices() {
        let kind = kind(sign);
        if last.is_some_and(|last| last != kind || kind == 2) {
            words.push(&line[start..at]);
            start = at;
        }
        last = Some(kind);
    }
    words.extend(last.map(|_| &line[start..]));
    words
}

/// The words that do not stay, put together. The space between two of them goes with them, and never ends one.
fn marks(words: &[&str], stays: &[bool]) -> Marks {
    let (mut marks, mut at) = (Marks::new(), 0);
    for (word, stays) in words.iter().zip(stays) {
        let (start, blank) = (at, word.trim().is_empty());
        at += word.len();
        match marks.last_mut() {
            _ if *stays => {}
            Some(last) if last.end == start => last.end = at,
            _ if !blank => marks.push(start..at),
            _ => {}
        }
    }
    let line = words.concat();
    marks.iter_mut().for_each(|mark| mark.end = mark.start + line[mark.clone()].trim_end().len());
    marks
}

#[cfg(test)]
mod tests {
    use super::changed;

    #[test]
    fn a_changed_line_says_which_words_did() {
        let marked = |before, after| {
            let [gone, come] = changed(before, after)?;
            let read = |line: &str, marks: super::Marks| marks.into_iter().map(|mark| line[mark].to_string()).collect();
            Some::<[Vec<String>; 2]>([read(before, gone), read(after, come)])
        };
        let words = marked("let count = stations.len();", "let total = stations.iter().count();").unwrap();
        assert_eq!(words, [vec!["count", "len"], vec!["total", "iter", ".count()"]]);
        let joined = marked("the bike", "the big red bike").unwrap();
        assert_eq!(joined, [vec![], vec!["big red"]], "a space between two words that changed is one of them");
        assert_eq!(marked("nothing of this", "one = two + 3"), None, "a line written anew has no marks");
        assert_eq!(marked("é = à1", "é = à2").unwrap(), [["à1"], ["à2"]]);
    }
}
