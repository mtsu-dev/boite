//! What an answer names to be seen: a picture, a film, a sound or a page. The core copies it, and a window draws it
//! where it is named. Both read an answer here, so that nothing is copied that is not drawn, or drawn as a mere link.

use percent_encoding::percent_decode_str;
use pulldown_cmark::{Event, Options, Parser, Tag};
use std::ops::Range;

/// Something that an answer names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Named {
    /// The lines it stands for, or, for one among other words, the place after the block that these words are.
    pub at: Range<usize>,
    /// Where it is written.
    from: usize,
    /// It has a line for itself.
    pub alone: bool,
    /// It is written as a picture is: `![]()`.
    pub is_picture: bool,
    /// Where it leads, as it is written.
    pub target: String,
    /// The paths that may be meant: with its `%20` read, then as it is written. None for what is on the web.
    pub paths: Vec<String>,
    /// What stands between its brackets.
    pub caption: String,
}

impl Named {
    /// The address of a picture that is on the web.
    pub fn address(&self) -> Option<&str> {
        let scheme = self.target.split_once("://").map(|(scheme, _)| scheme.to_ascii_lowercase());
        scheme.is_some_and(|scheme| scheme == "http" || scheme == "https").then_some(&self.target)
    }
}

/// The endings of what is seen or heard in a conversation.
const KINDS: [&str; 18] = [
    "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "svg", "mp4", "webm", "mov", "m4v", "mp3", "wav", "ogg",
    "flac", "m4a", "aac",
];

/// Whether a path names something that is seen or heard.
pub fn is_shown(path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let ending = path.rsplit_once('.').filter(|(name, _)| !name.is_empty() && !name.ends_with(['/', '\\']));
    ending.is_some_and(|(_, ending)| KINDS.iter().any(|kind| kind.eq_ignore_ascii_case(ending)))
}

/// Whether some words may name something to be seen: what is read of all that is said, before the rest of it is.
pub fn may_name(text: &str) -> bool {
    text.match_indices('.').any(|(at, _)| {
        let ending = text[at + 1..].split(|sign: char| !sign.is_ascii_alphanumeric()).next().unwrap_or_default();
        KINDS.iter().any(|kind| kind.eq_ignore_ascii_case(ending))
    })
}

/// All that an answer names, in the order of its lines. What is in code or in a formula is not named.
pub fn named(answer: &str) -> Vec<Named> {
    if !answer.contains("](") && !may_name(answer) {
        return Vec::new();
    }
    let text = without_formulas(answer);
    let (mut all, mut open) = (Vec::<Named>::new(), Vec::new());
    // The block at the top, or the entry of a list there, and what is words or code.
    let (mut block, mut spoken, mut code) = (0..0, Vec::new(), Vec::new());
    let mut link = 0..0;
    for (event, at) in Parser::new_ext(&text, Options::ENABLE_TABLES).into_offset_iter() {
        let (target, is_picture) = match &event {
            Event::Start(tag) => {
                if open.is_empty() || (open.len() == 1 && matches!(tag, Tag::Item)) {
                    block = at.clone();
                }
                open.push(());
                match tag {
                    // The words of a tight list have no paragraph of their own.
                    Tag::Paragraph | Tag::Item => spoken.push(at.clone()),
                    Tag::Link { .. } => link = at.clone(),
                    Tag::CodeBlock(_) | Tag::HtmlBlock => code.push(at.clone()),
                    _ => {}
                }
                match tag {
                    Tag::Image { dest_url, .. } => (dest_url.to_string(), true),
                    Tag::Link { dest_url, .. } if is_shown(dest_url) => (dest_url.to_string(), false),
                    _ => continue,
                }
            }
            Event::End(_) => {
                open.pop();
                continue;
            }
            Event::Code(words) => {
                code.push(at.clone());
                if !(is_shown(words) && lines(&text, &at).is_some() && is_path(words)) {
                    continue;
                }
                (words.to_string(), false)
            }
            _ => continue,
        };
        // A picture that leads somewhere stands for its link.
        let is_linked = is_picture && link.contains(&at.start);
        if is_linked && all.last().is_some_and(|last| !last.is_picture && last.from == link.start) {
            all.pop();
        }
        let own = lines(&text, if is_linked { &link } else { &at });
        if own.is_none() && !is_shown(&target) {
            continue;
        }
        let from = at.start;
        let words = &answer[at];
        let caption = words.find('[').zip(words.rfind("](")).filter(|(from, to)| from < to);
        let caption = caption.map(|(from, to)| words[from + 1..to].trim().to_string()).unwrap_or_default();
        let (alone, at) = (own.is_some(), own.unwrap_or_else(|| after(&text, &block)));
        all.push(Named { at, from, alone, is_picture, paths: paths(&target), target, caption });
    }
    // What Markdown reads as plain words: a path with a space in it, or one with nothing around it.
    for words in spoken {
        let mut from = words.start;
        for line in text[words.clone()].split_inclusive('\n') {
            let at = from..from + line.len();
            from = at.end;
            let own = at.start + (line.len() - line.trim_start().len())..at.start + line.trim_end().len();
            let meets = |other: &Range<usize>| other.start < own.end && own.start < other.end;
            let Some(lines) = lines(&text, &own).filter(|_| !own.is_empty() && !code.iter().any(meets)) else {
                continue;
            };
            if all.iter().any(|one| one.alone && meets(&one.at)) {
                continue;
            }
            let Some((target, is_picture, caption)) = plain(&text[own]) else { continue };
            all.push(Named {
                from: lines.start,
                at: lines,
                alone: true,
                is_picture,
                paths: paths(target),
                target: target.into(),
                caption: caption.trim().into(),
            });
        }
    }
    all.sort_by_key(|one| (one.at.start, one.from));
    all
}

/// A line that names something in a way that Markdown does not read: where it leads, whether as a picture, and its
/// caption.
fn plain(line: &str) -> Option<(&str, bool, &str)> {
    let linked = line.strip_prefix('!').unwrap_or(line).strip_prefix('[').and_then(|line| line.strip_suffix(')'));
    let (target, caption) = match linked.and_then(|line| line.split_once("](")) {
        Some((caption, target)) => (target.trim().trim_start_matches('<').trim_end_matches('>'), caption),
        None if is_path(line) => (line, ""),
        None => return None,
    };
    is_shown(target).then_some((target, line.starts_with('!'), caption))
}

/// Whether some words are a path or an address, and nothing more.
fn is_path(words: &str) -> bool {
    !words.contains(|sign: char| sign.is_whitespace() || "*()[]<>|\"`{}$".contains(sign))
}

/// The lines that hold this and nothing else. Four spaces in, they are code or belong to what is over them.
fn lines(text: &str, at: &Range<usize>) -> Option<Range<usize>> {
    let start = text[..at.start].rfind('\n').map_or(0, |end| end + 1);
    let end = text[at.end..].find('\n').map_or(text.len(), |end| at.end + end + 1);
    let before = &text[start..at.start];
    (before.len() <= 3 && before.trim().is_empty() && text[at.end..end].trim().is_empty()).then_some(start..end)
}

/// The place after a block.
fn after(text: &str, block: &Range<usize>) -> Range<usize> {
    let end = block.start + text[block.clone()].trim_end().len();
    let end = text[end..].find('\n').map_or(text.len(), |more| end + more + 1);
    end..end
}

/// The paths that are meant by what is written.
pub fn paths(path: &str) -> Vec<String> {
    let is_file = path.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"));
    let path = if is_file {
        let path = path[5..].strip_prefix("//").map(|path| path.strip_prefix("localhost").unwrap_or(path));
        let Some(path) = path.filter(|path| path.starts_with('/') && !path.starts_with("//")) else {
            return Vec::new();
        };
        path
    } else {
        path
    };
    // `file:///C:/a.png`, or `/C:/a.png` as some write it without its scheme.
    let is_disk = |path: &&str| matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    let path = path.strip_prefix('/').filter(is_disk).unwrap_or(path);
    // `12:30.png` is a file, and `C:/` a disk.
    let is_scheme = |scheme: &str| {
        let mut signs = scheme.chars();
        scheme.len() > 1
            && signs.next().is_some_and(|sign| sign.is_ascii_alphabetic())
            && signs.all(|sign| sign.is_ascii_alphanumeric() || "+.-".contains(sign))
    };
    if path.starts_with("//") || path.split_once(':').is_some_and(|(scheme, _)| is_scheme(scheme)) {
        return Vec::new();
    }
    let read = percent_decode_str(path).decode_utf8().unwrap_or(path.into());
    let mut paths = [&*read, path].map(slashes).to_vec();
    paths.dedup();
    paths.retain(|path| !path.is_empty());
    paths
}

/// A path as the core keeps it, or nothing for one of another machine.
pub fn slashes(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.starts_with("//") {
        return String::new();
    }
    let pieces = path.split('/').enumerate().filter(|(at, piece)| *piece != "." && (*at == 0 || !piece.is_empty()));
    pieces.map(|(_, piece)| piece).collect::<Vec<_>>().join("/")
}

/// The answer with nothing where a formula stands between two lines of `$$`: no fence begins there. Every other letter
/// keeps its place.
fn without_formulas(answer: &str) -> String {
    if !answer.contains("$$") && !answer.contains("\\[") {
        return answer.into();
    }
    let mut lines: Vec<_> = answer.split_inclusive('\n').map(String::from).collect();
    let (mut fence, mut at) = (None, 0);
    while at < lines.len() {
        let line =
            lines[at].trim_start_matches(|c: char| c.is_whitespace() || c.is_ascii_digit() || "-*+>.)".contains(c));
        let mark = ['`', '~'].map(|mark| (mark, line.len() - line.trim_start_matches(mark).len()));
        let mark = mark.into_iter().find(|(_, long)| *long >= 3);
        match (fence, mark) {
            (None, Some(_)) => fence = mark,
            (Some((mark, long)), Some((same, more)))
                if mark == same && more >= long && line.trim_end().len() == more =>
            {
                fence = None;
            }
            (None, None) => {
                let close = if line.starts_with("$$") { "$$" } else { "\\]" };
                let opens = line.starts_with("$$") || line.starts_with("\\[");
                if opens
                    && !line[2..].contains(close)
                    && let Some(more) = lines[at + 1..].iter().position(|line| line.contains(close))
                    && lines[at + 1 + more].trim_end().find(close) == Some(lines[at + 1 + more].trim_end().len() - 2)
                {
                    for line in &mut lines[at..=at + 1 + more] {
                        let words = line.trim_end_matches(['\r', '\n']).len();
                        line.replace_range(..words, &" ".repeat(words));
                    }
                    at += 1 + more;
                }
            }
            _ => {}
        }
        at += 1;
    }
    lines.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The paths of what an answer names, and what it stands after when it has no line for itself.
    fn read(answer: &str) -> Vec<(Vec<String>, Option<&str>)> {
        let last = |one: &Named| (!one.alone).then(|| answer[..one.at.start].trim_end().lines().last().unwrap_or(""));
        named(answer).into_iter().map(|one| (one.paths.clone(), last(&one))).collect()
    }

    #[test]
    fn a_picture_has_a_line_for_itself() {
        for (answer, wanted) in [
            ("Here:\n![home](./shots/home.png)\nand more", vec![vec!["shots/home.png"]]),
            ("![](a%20b.png)", vec![vec!["a b.png", "a%20b.png"]]),
            ("![](<a (b).png>)  \n\n  ![](/abs//c.png)", vec![vec!["a (b).png"], vec!["/abs/c.png"]]),
            (r"![](ui\a.png)", vec![vec!["ui/a.png"]]),
            ("![](out/page.html)", vec![vec!["out/page.html"]]),
            ("```md\n![](a.png)\n```", vec![]),
            ("    ![](a.png)", vec![]),
            ("`a\n![](a.png)\nb`", vec![]),
            ("![](https://example.com/a.png)", vec![vec![]]),
            ("![](//host/a.png)", vec![vec![]]),
            ("![](12:30.png)", vec![vec!["12:30.png"]]),
            ("- ```md\n  ![](a.png)\n  ```\n\n![](b.png)", vec![vec!["b.png"]]),
            ("$$\na\n~~~+b\n$$\n~~~\n![](a.png)\n~~~\n\n![](b.png)", vec![vec!["b.png"]]),
            ("```\n$$\n```\n![](a.png)\n$$", vec![vec!["a.png"]]),
            // Every other way that a line has to name one.
            ("[![A](a.png)](https://example.com/b.png)", vec![vec!["a.png"]]),
            ("![At noon: l'accueil](a.png \"Home\")", vec![vec!["a.png"]]),
            ("See\n\n[the shot](shots/a.png)\n", vec![vec!["shots/a.png"]]),
            ("`shots/a.png`", vec![vec!["shots/a.png"]]),
            ("shots/my_own_shot.png", vec![vec!["shots/my_own_shot.png"]]),
            ("![Two](my shots/é a.png)", vec![vec!["my shots/é a.png"]]),
            ("![](file:///tmp/a.png)", vec![vec!["/tmp/a.png"]]),
            ("![](file:///C:/me/a.png)", vec![vec!["C:/me/a.png"]]),
            ("![](/C:/me/a.png)", vec![vec!["C:/me/a.png"]]),
            (r"![](C:\me\a.png)", vec![vec!["C:/me/a.png"]]),
            ("![](file://host/a.png)", vec![vec![]]),
            ("![](~/a.svg)\n![](b.mp4)", vec![vec!["~/a.svg"], vec!["b.mp4"]]),
        ] {
            assert_eq!(
                read(answer),
                wanted
                    .into_iter()
                    .map(|paths| { (paths.into_iter().map(String::from).collect(), None) })
                    .collect::<Vec<_>>(),
                "{answer}"
            );
        }
    }

    #[test]
    fn a_picture_among_words_comes_after_them() {
        for (answer, wanted) in [
            (
                "Look at ![](a.png) and [this](b.png).\nThen go.\n\nDone.",
                vec![("a.png", "Then go."), ("b.png", "Then go.")],
            ),
            ("- one ![](a.png)\n  more\n- two\n\nDone.", vec![("a.png", "  more")]),
            ("- one\n  - two ![](a.png)\n- three", vec![("a.png", "  - two ![](a.png)")]),
            ("| a |\n| --- |\n| ![](a.png) |\n| b |\n\nDone.", vec![("a.png", "| b |")]),
            ("> said ![](a.png)\n> so\n\nDone.", vec![("a.png", "> so")]),
            ("I changed `src/logo.png` and [the code](src/map.ts).", vec![]),
        ] {
            let read = read(answer).into_iter().map(|(paths, after)| (paths[0].clone(), after.unwrap()));
            assert_eq!(
                read.collect::<Vec<_>>(),
                wanted.into_iter().map(|(path, after)| { (path.to_string(), after) }).collect::<Vec<_>>(),
                "{answer}"
            );
        }
    }

    #[test]
    fn a_caption_is_what_stands_between_the_brackets() {
        let read = named("![Avant, puis : l'accueil](shots/1.png)\n\n![](b.png)");
        assert_eq!(read.iter().map(|one| &*one.caption).collect::<Vec<_>>(), ["Avant, puis : l'accueil", ""]);
        assert!(named("![](https://example.com/a.png)")[0].address().is_some());
    }
}
