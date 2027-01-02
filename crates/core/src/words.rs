//! What is done to a text all over the core: put it on one line, cut it, hold it to a length.

use crate::error::{Result, refuse};
use base64::prelude::{BASE64_STANDARD, Engine};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// What somebody typed in a field, if it has a length that the field holds.
pub fn text(field: &str, text: &str, longest: usize, needed: bool) -> Result<String> {
    let text = text.trim();
    if needed && text.is_empty() || text.chars().count() > longest {
        refuse!("{field}: expected {} to {longest} characters", if needed { 1 } else { 0 });
    }
    Ok(text.into())
}

/// Whether it shows nothing: spaces, and the characters that Unicode draws as nothing, such as U+200B.
pub fn is_blank(text: &str) -> bool {
    let is_unseen = |c: char| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}')
            || matches!(c, '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}')
            || matches!(c, '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}')
            || matches!(c, '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}')
    };
    text.chars().all(is_unseen)
}

/// Its words on one line, a space between each.
pub fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The same, cut to `most` characters with the dots that say so.
pub fn short(text: &str, most: usize) -> String {
    let line = line(text);
    if line.chars().count() <= most { line } else { start(&line, most - 3) + "..." }
}

pub fn start(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

pub fn end(text: &str, most: usize) -> String {
    text.chars().skip(text.chars().count().saturating_sub(most)).collect()
}

/// Leaves only the last `most` bytes of a text that grows. Gives how many left it.
pub fn keep_end(text: &mut String, most: usize) -> usize {
    let over = text.ceil_char_boundary(text.len().saturating_sub(most));
    text.drain(..over);
    over
}

/// Its start, with a sign that there was more.
pub fn cut(text: &str, most: usize) -> String {
    let mut cut = start(text, most);
    if cut.len() < text.len() {
        cut += "...";
    }
    cut
}

/// Its start, with a line that says it was cut and what there is to know of the `rest`.
pub fn capped(text: &str, most: usize, rest: &str) -> String {
    let capped = start(text, most);
    if capped.len() < text.len() { format!("{capped}\n[Cut at {most} characters{rest}.]") } else { capped }
}

/// The ending of the name of a file, in small letters. One without a dot has none.
pub fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or("", |(_, extension)| extension).to_lowercase()
}

/// It as a part of an address.
pub fn escaped(text: &str) -> String {
    const PLAIN: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');
    utf8_percent_encode(text, PLAIN).to_string()
}

/// An address that is the file itself.
pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", BASE64_STANDARD.encode(bytes))
}

/// How many of these lines fit in so many characters. The first always does.
pub fn fitting(lines: &[String], room: usize) -> usize {
    let mut long = 0;
    let fits = |line: &&String| {
        long += line.chars().count() + 1;
        long <= room
    };
    lines.iter().take_while(fits).count().max(1).min(lines.len())
}

/// The lines that fit, and how many are left: `12 <more>`.
pub fn list(lines: &[String], room: usize, more: &str) -> String {
    let fits = fitting(lines, room);
    let shown = lines[..fits].join("\n");
    if fits == lines.len() { shown } else { format!("{shown}\n{} {more}", lines.len() - fits) }
}

/// The parts of a text that are there, one after the other.
pub fn joined(parts: impl IntoIterator<Item = Option<String>>, between: &str) -> String {
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(between)
}

/// Names as a person says them: `A, B and C`.
pub fn and(names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        names => names.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::is_blank;

    #[test]
    fn a_text_of_characters_drawn_as_nothing_is_blank() {
        assert!(["", " \n", "\u{200b}\u{200b}", "\u{feff} \u{2060}", "\u{3164}"].into_iter().all(is_blank));
        assert!(!["a\u{200b}", "\u{1f468}\u{200d}\u{1f4bb}", "."].into_iter().any(is_blank));
    }
}
