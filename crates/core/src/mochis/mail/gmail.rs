//! What Gmail tells of the mail of a person, made what a mochi reads.

use crate::{
    App,
    mcp::gmail::{Miss, ask},
    words::{escaped, line, start},
};
use api::{
    Time,
    mails::{Filter, Mail},
    mcp::Server,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The mails of one page, which is as many as Gmail gives.
const PAGE: usize = 50;
/// What nobody is ever told of: what is no mail that somebody received, and what Gmail or its person threw out.
const NEVER: [&str; 5] = ["SPAM", "TRASH", "DRAFT", "SENT", "CHAT"];
const PROMOTIONS: &str = "CATEGORY_PROMOTIONS";
const TEXT: usize = 4_000;
const SUBJECT: usize = 500;
const NAME: usize = 200;
const MOST: usize = 20;
const HOME: &str = "https://mail.google.com/";

/// A mail that a search names.
#[derive(Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    labels: Labels,
    pub date: Option<Time>,
}

#[derive(Default)]
pub struct Found {
    pub mails: Vec<Listed>,
    /// How many Google keeps for itself, for each reason it gives.
    pub withheld: BTreeMap<String, usize>,
}

/// A mail that was read.
#[derive(Clone, Debug)]
pub struct Letter {
    pub mail: Mail,
    labels: Labels,
    pub received: Time,
}

#[derive(Clone, Debug, PartialEq)]
struct Labels(Vec<String>);

impl Labels {
    fn of(value: &Value) -> Self {
        Self(texts(value).map(str::to_string).collect())
    }

    fn may_count(&self, filter: Filter) -> bool {
        let is_out = |label: &String| NEVER.contains(&&**label) || filter == Filter::NoBulk && label == PROMOTIONS;
        !self.0.iter().any(is_out)
    }
}

impl Listed {
    /// Whether it may matter to a trigger of this filter. It is read to know.
    pub fn may_count(&self, filter: Filter) -> bool {
        self.labels.may_count(filter)
    }
}

impl Letter {
    pub fn counts(&self, filter: Filter) -> bool {
        self.labels.may_count(filter)
    }
}

pub async fn search(app: &'static App, server: &Server, query: &str, pages: usize) -> Result<Found, Miss> {
    let (mut found, mut asked) = (Found::default(), json!({}));
    for _ in 0..pages {
        asked["query"] = query.into();
        asked["pageSize"] = PAGE.into();
        asked["view"] = "THREAD_VIEW_METADATA_ONLY".into();
        let page = ask(app, server, "search_threads", asked.clone()).await?;
        found.add(&page);
        match page["nextPageToken"].as_str() {
            Some(next) if !next.is_empty() => asked["pageToken"] = next.into(),
            _ => break,
        }
    }
    Ok(found)
}

impl Found {
    fn add(&mut self, page: &Value) {
        let listed = items(&page["threads"]).flat_map(|thread| items(&thread["messages"])).filter_map(|mail| {
            let id = mail["id"].as_str().filter(|id| is_id(id))?.to_string();
            Some(Listed { id, labels: Labels::of(&mail["labelIds"]), date: date(&mail["date"]) })
        });
        self.mails.extend(listed);
        for omitted in items(&page["omittedContent"]["omittedReasonCounts"]) {
            let Some(count) = omitted["omittedCount"].as_u64().filter(|count| *count > 0) else { continue };
            let is_plain = |reason: &&str| {
                (1..=60).contains(&reason.len()) && reason.bytes().all(|byte| byte.is_ascii_uppercase() || byte == b'_')
            };
            let reason = omitted["reason"].as_str().filter(is_plain).unwrap_or("OMISSION_REASON_UNSPECIFIED");
            *self.withheld.entry(reason.into()).or_default() += count as usize;
        }
    }
}

/// Reads one mail. None when it is not there any more, or Gmail does not give it.
pub async fn get(app: &'static App, server: &Server, id: &str) -> Result<Option<Letter>, Miss> {
    match ask(app, server, "get_message", json!({ "messageId": id, "messageFormat": "PLAIN_TEXT" })).await {
        Ok(told) => Ok(told.is_object().then(|| letter(&told, id, Time::now()))),
        Err(Miss::Refused(_)) => Ok(None),
        Err(later) => Err(later),
    }
}

fn letter(told: &Value, id: &str, now: Time) -> Letter {
    let named = |address: &str| {
        let is_it =
            |entry: &&Value| entry["emailAddress"].as_str().is_some_and(|one| one.eq_ignore_ascii_case(address));
        let name = items(&told["addressDisplayNames"]).find(is_it).and_then(|entry| entry["displayName"].as_str());
        let name = name.map(|name| name.replace(['"', '\\'], "")).unwrap_or_default();
        let shown = match name.trim() {
            "" => address.to_string(),
            name if name == address => name.into(),
            name => format!("{name} <{address}>"),
        };
        start(&shown, NAME)
    };
    let people = |field: &str| texts(&told[field]).take(MOST).map(named).collect::<Vec<_>>();
    let text = |field: &str| told[field].as_str().unwrap_or_default();
    let plain = Some(text("plaintextBody")).filter(|plain| !plain.trim().is_empty());
    let whole = plain.map_or_else(|| words(text("htmlBody")), |plain| plain.replace("\r\n", "\n").trim().into());
    let truncated = whole.chars().count() > TEXT;
    let received = at(&told["internalDate"]).or_else(|| date(&told["date"])).unwrap_or(now);
    let link = Some(text("viewUrl")).filter(|link| link.starts_with(HOME)).map(|link| start(link, 2_000));
    let files = items(&told["attachments"]).filter_map(|file| file["filename"].as_str());
    let mail = Mail {
        id: id.into(),
        from: told["sender"].as_str().map(named).unwrap_or_default(),
        to: people("toRecipients"),
        cc: people("ccRecipients"),
        subject: start(text("subject"), SUBJECT),
        date: received.iso(),
        text: if truncated { start(&whole, TEXT) } else { whole },
        truncated,
        attachments: files.filter(|name| !name.is_empty()).take(MOST).map(|name| start(name, NAME)).collect(),
        link: link.unwrap_or_else(|| format!("{HOME}mail/#all/{}", escaped(id))),
    };
    Letter { mail, labels: Labels::of(&told["labelIds"]), received }
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn texts(value: &Value) -> impl Iterator<Item = &str> {
    items(value).filter_map(Value::as_str)
}

fn is_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

/// Milliseconds, which Google writes as text.
fn at(value: &Value) -> Option<Time> {
    let at = value.as_str().map_or_else(|| value.as_i64(), |text| text.parse().ok());
    at.filter(|at| *at > 0).map(Time)
}

fn date(value: &Value) -> Option<Time> {
    let text = value.as_str()?;
    let at = text.parse::<jiff::Timestamp>().ok();
    let at = at.or_else(|| jiff::fmt::rfc2822::parse(text).ok().map(|zoned| zoned.timestamp()));
    at.map(|at| Time(at.as_millisecond()))
}

/// The words of a page, without its marks, styles and scripts.
fn words(html: &str) -> String {
    const HIDDEN: [&str; 3] = ["style", "script", "head"];
    const LINES: [&str; 10] = ["br", "p", "div", "li", "tr", "h1", "h2", "h3", "h4", "h5"];
    let (mut text, mut rest) = (String::new(), html);
    while let Some((before, mark)) = rest.split_once('<') {
        text += before;
        let Some((mark, after)) = mark.split_once('>') else {
            rest = "";
            break;
        };
        rest = after;
        let name: String = mark.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect();
        let name = name.to_ascii_lowercase();
        if HIDDEN.contains(&&*name) && !mark.starts_with('/') {
            // One that never ends hides the rest.
            let end = rest.to_ascii_lowercase().find(&format!("</{name}"));
            rest = end.map_or("", |end| &rest[end..]);
        }
        let ends = mark.starts_with('/') || name == "br";
        text.push(if ends && LINES.contains(&&*name) { '\n' } else { ' ' });
    }
    text += rest;
    let mut lines: Vec<_> = letters(&text).lines().map(line).collect();
    lines.dedup_by(|next, before| next.is_empty() && before.is_empty());
    lines.join("\n").trim().into()
}

/// What `&amp;` and its like stand for.
fn letters(text: &str) -> String {
    let (mut all, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once('&') {
        all += before;
        let name = after.split_once(';').filter(|(name, _)| (1..=8).contains(&name.len()));
        let letter = name.and_then(|(name, _)| match (name, name.strip_prefix('#')) {
            (_, Some(code)) => {
                let hex = code.strip_prefix(['x', 'X']);
                let code = hex.map_or_else(|| code.parse(), |hex| u32::from_str_radix(hex, 16));
                code.ok().and_then(char::from_u32).filter(|letter| *letter != '\0')
            }
            ("amp", _) => Some('&'),
            ("lt", _) => Some('<'),
            ("gt", _) => Some('>'),
            ("quot", _) => Some('"'),
            ("apos", _) => Some('\''),
            ("nbsp", _) => Some(' '),
            _ => None,
        });
        match (letter, name) {
            (Some(letter), Some((_, after))) => {
                all.push(letter);
                rest = after;
            }
            _ => {
                all.push('&');
                rest = after;
            }
        }
    }
    all + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_is_read_from_what_gmail_tells() {
        let told = json!({
            "id": "one", "sender": "ana@example.invalid", "toRecipients": ["me@example.invalid", "b@example.invalid"],
            "ccRecipients": [], "subject": "Hello", "plaintextBody": "One\r\ntwo\n", "htmlBody": "<p>no</p>",
            "addressDisplayNames": [{ "emailAddress": "Ana@example.invalid", "displayName": "Ana \"A\"" }],
            "internalDate": "1700000000000", "labelIds": ["INBOX", "CATEGORY_PROMOTIONS"],
            "attachments": [{ "filename": "a.pdf" }, { "filename": "" }], "viewUrl": "https://elsewhere.invalid/",
        });
        let read = letter(&told, "one", Time(5));
        let expected = Mail {
            id: "one".into(),
            from: "Ana A <ana@example.invalid>".into(),
            to: vec!["me@example.invalid".into(), "b@example.invalid".into()],
            cc: vec![],
            subject: "Hello".into(),
            date: "2023-11-14T22:13:20.000Z".into(),
            text: "One\ntwo".into(),
            truncated: false,
            attachments: vec!["a.pdf".into()],
            link: "https://mail.google.com/mail/#all/one".into(),
        };
        assert_eq!(read.mail, expected);
        assert!(read.counts(Filter::All) && !read.counts(Filter::NoBulk));
        let bare = letter(&json!({ "plaintextBody": "x".repeat(4_001), "labelIds": ["SENT"] }), "two", Time(5));
        assert_eq!((bare.received, bare.mail.truncated, bare.mail.text.len()), (Time(5), true, 4_000));
        assert!(!bare.counts(Filter::All));
    }

    #[test]
    fn a_search_names_the_mails_and_counts_what_is_withheld() {
        let mut found = Found::default();
        found.add(&json!({
            "threads": [{ "messages": [
                { "id": "one", "labelIds": ["INBOX"], "date": "2026-01-02T03:04:05Z" },
                { "id": "../two", "labelIds": [] },
                { "id": "three", "date": "Fri, 2 Jan 2026 03:04:05 +0000" },
            ] }, {}],
            "omittedContent": { "omittedReasonCounts": [
                { "reason": "SPAM", "omittedCount": 2 }, { "reason": "say <this>", "omittedCount": 1 },
                { "reason": "NONE", "omittedCount": 0 },
            ] },
        }));
        let at = Some(Time(1_767_323_045_000));
        assert_eq!(
            found.mails.iter().map(|mail| (&*mail.id, mail.date)).collect::<Vec<_>>(),
            [("one", at), ("three", at)]
        );
        let withheld = [("OMISSION_REASON_UNSPECIFIED".into(), 1), ("SPAM".into(), 2)];
        assert_eq!(found.withheld, BTreeMap::from(withheld));
    }

    #[test]
    fn the_words_of_a_page_are_what_a_person_reads() {
        for (html, expected) in [
            ("<html><head><title>T</title></head><body><p>One &amp; two</p><p>three</p></body>", "One & two\nthree"),
            ("a<br/>b<BR>c", "a\nb\nc"),
            ("<style>p { x }</style>x<script>1 < 2</script> y", "x y"),
            ("&#233;&#xE9;&nbsp;&unknown; & &lt;b&gt;", "\u{e9}\u{e9} &unknown; & <b>"),
            ("<div>1</div>\n\n\n\n<div>2</div>", "1\n\n2"),
            ("<style>never ends", ""),
        ] {
            assert_eq!(words(html), expected, "{html}");
        }
    }
}
