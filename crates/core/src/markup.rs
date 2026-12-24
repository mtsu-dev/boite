//! The tags and the styles of a page, read the way a browser does: enough to find what a page names, and to change that
//! without touching the rest.

use crate::words;
use std::ops::Range;

/// What is inside these is text, whatever it looks like.
const TEXTS: [&str; 4] = ["script", "style", "textarea", "title"];

/// A tag, and where it is.
pub struct Tag {
    /// In small letters. That of a tag that closes starts with `/`.
    pub name: String,
    pub at: Range<usize>,
    /// Each with the place of its value, which is empty for one that has none.
    pub attributes: Vec<(String, Range<usize>)>,
    /// The text behind it, when that is no markup.
    pub body: Range<usize>,
}

impl Tag {
    pub fn value<'a>(&self, page: &'a str, attribute: &str) -> Option<&'a str> {
        self.attributes.iter().find(|(name, _)| name == attribute).map(|(_, at)| page[at.clone()].trim())
    }
}

/// The tags of a page. Comments and what a script spells are none.
pub fn tags(page: &str) -> Vec<Tag> {
    let (mut tags, mut from) = (vec![], 0);
    while let Some(open) = page[from..].find('<').map(|found| from + found) {
        let rest = &page[open + 1..];
        if rest.starts_with("!--") {
            from = rest.find("-->").map_or(page.len(), |end| open + 1 + end + 3);
            continue;
        }
        if !rest.trim_start_matches('/').starts_with(|letter: char| letter.is_ascii_alphabetic()) {
            from = open + 1;
            continue;
        }
        let Some(mut tag) = tag(page, open) else { break };
        from = tag.at.end;
        if TEXTS.contains(&&*tag.name) {
            let close = format!("</{}", tag.name);
            // `</titles>` closes no title.
            let closes = |bytes: &[u8]| {
                let (name, next) = bytes.split_at(close.len());
                name.eq_ignore_ascii_case(close.as_bytes())
                    && (next[0].is_ascii_whitespace() || b"/>".contains(&next[0]))
            };
            let end = page.as_bytes()[from..].windows(close.len() + 1).position(closes);
            tag.body = from..end.map_or(page.len(), |end| from + end);
            from = tag.body.end;
        }
        tags.push(tag);
    }
    tags
}

/// The tag that opens at a place, or nothing when it never ends.
fn tag(page: &str, open: usize) -> Option<Tag> {
    let bytes = page.as_bytes();
    let find =
        |from: usize, is: &dyn Fn(u8) -> bool| Some(from + bytes.get(from..)?.iter().position(|byte| is(*byte))?);
    let space = |byte: u8| byte.is_ascii_whitespace();
    let mut at = find(open + 2, &|byte| space(byte) || b"/>".contains(&byte))?;
    let name = page[open + 1..at].to_lowercase();
    let mut attributes = vec![];
    loop {
        at = find(at, &|byte| !space(byte) && byte != b'/')?;
        if bytes[at] == b'>' {
            return Some(Tag { name, at: open..at + 1, attributes, body: 0..0 });
        }
        let named = at;
        at = find(at + 1, &|byte| space(byte) || b"=/>".contains(&byte))?;
        let named = page[named..at].to_lowercase();
        let next = find(at, &|byte| !space(byte))?;
        if bytes[next] != b'=' {
            attributes.push((named, at..at));
            continue;
        }
        at = find(next + 1, &|byte| !space(byte))?;
        let quote = bytes[at];
        let value = if matches!(quote, b'"' | b'\'') {
            at + 1..find(at + 1, &|byte| byte == quote)?
        } else {
            at..find(at, &|byte| space(byte) || byte == b'>')?
        };
        at = value.end + usize::from(bytes[value.end] == quote);
        attributes.push((named, value));
    }
}

/// The title a page gives itself.
pub fn title(page: &str) -> Option<String> {
    let title = tags(page).into_iter().find(|tag| tag.name == "title")?;
    let words = words::line(&page[title.body]);
    Some(words).filter(|title| !title.is_empty())
}

/// A style with spaces for its comments, each letter where it was.
pub fn without_comments(css: &str) -> String {
    let (mut plain, mut from) = (String::new(), 0);
    while let Some(open) = css[from..].find("/*").map(|found| from + found) {
        let end = css[open + 2..].find("*/").map_or(css.len(), |found| open + 2 + found + 2);
        plain += &css[from..open];
        plain += &" ".repeat(end - open);
        from = end;
    }
    plain + &css[from..]
}

/// The variables a style sets, each with its first value.
pub fn variables(css: &str) -> Vec<(String, String)> {
    let mut variables: Vec<(String, String)> = vec![];
    for rule in without_comments(css).split(['{', '}', ';']) {
        let Some((name, value)) = rule.split_once(':') else { continue };
        let (name, value) = (name.trim(), value.trim());
        let plain = |letter: char| letter.is_ascii_alphanumeric() || "_-".contains(letter);
        if name.starts_with("--")
            && (3..=66).contains(&name.len())
            && name.chars().all(plain)
            && (1..=180).contains(&value.len())
            && !value.contains('<')
            && variables.iter().all(|(known, _)| known != name)
        {
            variables.push((name.into(), value.into()));
        }
    }
    variables
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_read_as_a_browser_does() {
        let page = "<!-- <a> --><DIV class=x data-a='1 > 0'>2 < 3<br/></div><script>'<b>'</script ><p";
        let read: Vec<_> = tags(page).iter().map(|tag| (tag.name.clone(), page[tag.at.clone()].to_string())).collect();
        let wanted = [
            ("div", "<DIV class=x data-a='1 > 0'>"),
            ("br", "<br/>"),
            ("/div", "</div>"),
            ("script", "<script>"),
            ("/script", "</script >"),
        ];
        assert_eq!(read, wanted.map(|(name, text)| (name.to_string(), text.to_string())));
        assert_eq!(tags(page)[0].value(page, "data-a"), Some("1 > 0"));
        let bare = "<p hidden title = a open>";
        let read = ["hidden", "title", "open", "class"].map(|name| tags(bare)[0].value(bare, name));
        assert_eq!(read, [Some(""), Some("a"), Some(""), None]);
        assert_eq!(title("<svg></svg><title>\n A  plan </title>").as_deref(), Some("A plan"));
        assert_eq!(title("<title>What </titles> is</title>").as_deref(), Some("What </titles> is"));
    }

    #[test]
    fn a_style_sets_variables() {
        let css = "/* --no: 1; */ :root{ --bg : #fff; --gap:8px} a{--bg:red;color:var(--bg)}";
        let read = variables(css);
        assert_eq!(read, [("--bg", "#fff"), ("--gap", "8px")].map(|(name, value)| (name.into(), value.into())));
    }
}
