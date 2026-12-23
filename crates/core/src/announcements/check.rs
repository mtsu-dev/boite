//! What makes sense in the file of the team. One announcement that does not leaves the others.

use crate::{error::log, store::Db};
use anyhow::{Context, bail, ensure};
use api::announcements::Announcement;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::Value;
use std::cmp::Ordering;

/// Bytes of the file, and announcements in it.
pub const LARGEST: usize = 256 << 10;
const MOST: usize = 100;
/// Characters of a name, of a title, of a text and of an address.
pub const NAME: usize = 80;
const TITLE: usize = 120;
const BODY: usize = 4000;
const ADDRESS: usize = 2000;

pub fn parse(db: &Db, text: &str) -> anyhow::Result<Vec<Announcement>> {
    #[derive(Deserialize)]
    struct File {
        version: u32,
        items: Vec<Value>,
    }
    ensure!(text.len() <= LARGEST, "the file is {} bytes; expected at most {LARGEST}", text.len());
    let File { version, items } = serde_json::from_str(text)?;
    ensure!(version == 1, "version is {version}; expected 1");
    ensure!(items.len() <= MOST, "items holds {} entries; expected at most {MOST}", items.len());
    let mut kept = Vec::<Announcement>::new();
    for (index, item) in items.into_iter().enumerate() {
        match check(db, item) {
            Ok(item) if kept.iter().any(|other| other.id == item.id) => {
                log!("announcements: items[{index}].id is \"{}\", as an earlier one; the item is left out", item.id);
            }
            Ok(item) => kept.push(item),
            Err(error) => log!("announcements: items[{index}]: {error:#}; the item is left out"),
        }
    }
    Ok(kept)
}

fn check(db: &Db, item: Value) -> anyhow::Result<Announcement> {
    let item: Announcement = serde_json::from_value(item)?;
    ensure!(is_name(&item.id), "id expects lowercase letters, digits and inner dashes, at most {NAME} characters");
    for date in [&item.at].into_iter().chain(&item.expires) {
        ensure!(is_date(db, date), "{date} is no date, such as \"2026-12-04\"");
    }
    if let Some(channels) = &item.channels {
        let twice = channels.iter().enumerate().any(|(place, channel)| channels[..place].contains(channel));
        ensure!(!channels.is_empty() && !twice, "channels expects each channel once, or no field for all");
    }
    for version in item.min_version.iter().chain(&item.max_version) {
        ensure!(is_version(version), "{version} is no version, such as \"2.1.0\"");
    }
    if let (Some(least), Some(most)) = (&item.min_version, &item.max_version) {
        ensure!(crate::providers::newest::compare(least, most) != Ordering::Greater, "maxVersion is before minVersion");
    }
    if let Some(address) = &item.url {
        ensure!(is_address(address), "url expects an https:// address of at most {ADDRESS} characters");
    }
    ensure!(item.text.contains_key("en"), "text.en is missing");
    for (language, words) in &item.text {
        ensure!(is_language(language), "text has the key {language}; expected a language code such as \"en\"");
        ensure!(is_line(&words.title, TITLE), "text.{language}.title expects one line of 1 to {TITLE} characters");
        if words.body.trim().is_empty() || words.body.chars().count() > BODY || words.body.contains(is_odd) {
            bail!("text.{language}.body expects plain text of 1 to {BODY} characters");
        }
    }
    Ok(item)
}

/// A line of plain text that says something.
pub fn is_line(text: &str, most: usize) -> bool {
    let is_whole = |letter: char| !letter.is_control() && !matches!(letter, '\u{2028}' | '\u{2029}');
    !text.trim().is_empty() && text.chars().count() <= most && text.chars().all(is_whole)
}

/// What no text needs: a control character other than the end of a line or a tab.
fn is_odd(letter: char) -> bool {
    letter.is_control() && !matches!(letter, '\n' | '\t') || matches!(letter, '\u{2028}' | '\u{2029}')
}

fn is_name(id: &str) -> bool {
    let is_part = |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-';
    !id.is_empty() && id.len() <= NAME && id.chars().all(is_part) && !id.starts_with('-') && !id.ends_with('-')
}

fn is_language(code: &str) -> bool {
    let (language, country) = code.split_once('-').unwrap_or((code, "XX"));
    language.len() == 2
        && country.len() == 2
        && language.chars().all(|letter| letter.is_ascii_lowercase())
        && country.chars().all(|letter| letter.is_ascii_uppercase())
}

/// A day of ours, alone or with a time.
pub fn is_date(db: &Db, text: &str) -> bool {
    let Some((day, rest)) = text.split_at_checked(10) else { return false };
    day.parse::<Date>().is_ok() && (rest.is_empty() || rest.starts_with('T')) && db.moment(text).is_some()
}

/// Three numbers, and what may follow them.
pub fn is_version(text: &str) -> bool {
    let (version, built) = text.split_once('+').map_or((text, None), |(version, built)| (version, Some(built)));
    let (numbers, tag) = version.split_once('-').map_or((version, None), |(numbers, tag)| (numbers, Some(tag)));
    let is_number = |part: &str| {
        !part.is_empty()
            && part.chars().all(|letter| letter.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'))
    };
    let is_word =
        |part: &str| !part.is_empty() && part.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-');
    let is_mere = |part: &str| part.chars().all(|letter| letter.is_ascii_digit());
    numbers.split('.').count() == 3
        && numbers.split('.').all(is_number)
        && tag.is_none_or(|tag| tag.split('.').all(|part| is_word(part) && (!is_mere(part) || is_number(part))))
        && built.is_none_or(|built| built.split('.').all(is_word))
}

fn is_address(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("https://") else { return false };
    let is_plain = |letter: char| !letter.is_whitespace() && !letter.is_control() && letter != '\\';
    text.len() <= ADDRESS && !rest.is_empty() && !rest.starts_with('/') && rest.chars().all(is_plain)
}

/// The file may be the one of another machine, or an old one: what is kept of it is read again with the same eyes.
pub fn again(db: &Db, items: Vec<Value>) -> anyhow::Result<Vec<Announcement>> {
    parse(db, &serde_json::json!({ "version": 1, "items": items }).to_string()).context("the announcements kept there")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_a_name_and_an_address_have_their_shape() {
        for good in ["2.1.0", "2.2.0-nightly.20261204.1", "0.0.0-dev", "1.0.0+build.007"] {
            assert!(is_version(good), "{good}");
        }
        for bad in ["2.1", "v2.1.0", "02.1.0", "2.1.0-", "2.1.0-beta.01", "2.1.x", ""] {
            assert!(!is_version(bad), "{bad}");
        }
        assert!(is_name("2026-12-04-release") && !is_name("-a") && !is_name("A") && !is_name(&"a".repeat(NAME + 1)));
        assert!(is_address("https://example.com/a?b=c") && !is_address("https:///a") && !is_address("http://a"));
        assert!(!is_address("https://example.com/a b") && !is_address(r"https://example.com\a"));
        assert!(is_language("fr") && is_language("pt-BR") && !is_language("french") && !is_language("pt-br"));
    }
}
