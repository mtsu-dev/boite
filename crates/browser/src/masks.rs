//! What an agent is not told of a request: a password, a token, a cookie. How long each was takes its place.

use crate::net::Headers;
use serde_json::{Value, json};

pub const HIDDEN: &str = "<hidden, ";

fn hidden(value: &str) -> String {
    format!("{HIDDEN}{} characters>", value.chars().count())
}

/// Whether a header, a parameter or a field of this name holds what opens an account, however it is written:
/// `api_key`, `APIKeys`, `apikey`, `user[password]`. A token that only turns the pages of a list does not.
fn is_secret(name: &str) -> bool {
    const ENDS: [&str; 18] = [
        "cookie",
        "authorization",
        "passwd",
        "password",
        "secret",
        "session",
        "sessionid",
        "sessid",
        "credential",
        "signature",
        "token",
        "apikey",
        "accesskey",
        "privatekey",
        "secretkey",
        "signingkey",
        "clientkey",
        "encryptionkey",
    ];
    // Too short to be looked for inside a word: `compass`, `spin`.
    const WORDS: [&str; 10] = ["auth", "pass", "pwd", "otp", "totp", "pin", "cvc", "cvv", "csrf", "xsrf"];
    let one = |word: &str| word.strip_suffix('s').unwrap_or(word).to_owned();
    let whole = one(&name.chars().filter(|letter| letter.is_alphanumeric()).collect::<String>().to_lowercase());
    let last = last_word(name);
    let is_word = WORDS.contains(&last.as_str()) || WORDS.contains(&one(&last).as_str());
    is_word || (ENDS.iter().any(|end| whole.ends_with(end)) && !turns_pages(&whole))
}

/// The last word of a name, whose words are told apart by a sign or by a capital.
fn last_word(name: &str) -> String {
    let letters: Vec<char> = name.trim_end_matches(|letter: char| !letter.is_alphanumeric()).chars().collect();
    let begins = |at: &usize| {
        let Some(before) = at.checked_sub(1).map(|before| letters[before]) else { return true };
        let small_next = letters.get(at + 1).is_some_and(|next| next.is_lowercase());
        !before.is_alphanumeric() || (letters[*at].is_uppercase() && (!before.is_uppercase() || small_next))
    };
    let from = (0..letters.len()).rev().find(begins).unwrap_or_default();
    letters[from..].iter().collect::<String>().to_lowercase()
}

/// Exactly these names: `page_access_token` opens an account and only mentions a page.
fn turns_pages(whole: &str) -> bool {
    let Some(kind) = whole.strip_suffix("token") else { return false };
    let of = ["next", "previous", "prev"].iter().find_map(|way| kind.strip_prefix(way));
    matches!(of.unwrap_or(kind), "page" | "continuation" | "pagination" | "cursor") || of == Some("")
}

pub fn masked_headers(headers: &Headers) -> Headers {
    let masked = |name: &str, value: &str| match name.to_lowercase().as_str() {
        _ if is_secret(name) => hidden(value),
        "location" | "content-location" | "referer" => masked_address(value),
        _ => value.chars().take(2000).collect(),
    };
    headers.iter().map(|(name, value)| (name.to_lowercase(), masked(name, value))).collect()
}

/// An address without who signs in by it, and with the secrets of its query hidden.
pub fn masked_address(url: &str) -> String {
    let url = url.split('#').next().unwrap_or_default();
    let (place, query) = url.split_once('?').map_or((url, None), |(place, query)| (place, Some(query)));
    let place = match place.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            format!("{scheme}://{}{path}", host.rsplit('@').next().unwrap_or_default())
        }
        None => place.into(),
    };
    let query = query.map(|query| format!("?{}", masked_form(query))).unwrap_or_default();
    (place + &query).chars().take(4000).collect()
}

fn masked_form(form: &str) -> String {
    let pair = |pair: &str| match pair.split_once('=') {
        Some((name, value)) if is_secret(&decoded(name)) => format!("{name}={}", hidden(&decoded(value))),
        _ => pair.into(),
    };
    form.split('&').map(pair).collect::<Vec<_>>().join("&")
}

/// `user%5Bname%5D` as it was before it went into a form.
fn decoded(text: &str) -> String {
    let (mut out, mut rest) = (Vec::with_capacity(text.len()), text.as_bytes());
    while let [first, after @ ..] = rest {
        let code = after.get(..2).and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok());
        (rest, _) = match (first, code) {
            (b'%', Some(code)) => (&after[2..], out.push(code)),
            (b'+', _) => (after, out.push(b' ')),
            _ => (after, out.push(*first)),
        };
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn masked_body(body: &str) -> String {
    if let Ok(mut json) = serde_json::from_str::<Value>(body) {
        mask(&mut json);
        return json.to_string();
    }
    let form = body.split_once('=').is_some_and(|(name, _)| !name.contains(|letter: char| " {[<\"\n".contains(letter)));
    if form && !body.contains('\n') { masked_form(body) } else { masked_text(body) }
}

fn mask(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                match value {
                    Value::Null | Value::Bool(_) => {}
                    Value::String(text) if is_secret(name) => *text = hidden(text),
                    value if is_secret(name) => *value = hidden(&value.to_string()).into(),
                    value => mask(value),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(mask),
        // JSON sent as the text of a field.
        Value::String(text) if text.starts_with(['{', '[']) => *text = masked_body(text),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// JSON inside something else, such as the script of a page, or cut short: hides what follows each name of a secret.
fn masked_text(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(colon) = rest.find(':') {
        let (before, after) = rest.split_at(colon + 1);
        let name = before[..colon].trim_end().strip_suffix('"').map(|name| name.rsplit('"').next().unwrap_or(name));
        out.push_str(before);
        rest = after;
        if name.is_some_and(is_secret) {
            let value = after.trim_start();
            let (value, next) = value.split_at(value_end(value));
            if !matches!(value.trim_end(), "" | "null" | "true" | "false") {
                out.push_str(&json!(hidden(value.trim_matches('"'))).to_string());
                rest = next;
            }
        }
    }
    out + rest
}

/// Where the value that begins a text ends, at the end of the text when it was cut short.
fn value_end(text: &str) -> usize {
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    for (at, letter) in text.char_indices() {
        match letter {
            _ if escaped => escaped = false,
            '\\' => escaped = quoted,
            '"' if quoted && depth == 0 => return at + 1,
            '"' => quoted = !quoted,
            _ if quoted => {}
            '[' | '{' => depth += 1,
            ',' | '\n' | ']' | '}' if depth == 0 => return at,
            ']' | '}' if depth == 1 => return at + 1,
            ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    text.len()
}

/// An address without what can hold a secret: who asks, its query and its fragment.
pub fn bare(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let (scheme, rest) = url.split_once("://").map_or(("", url), |(scheme, rest)| (scheme, rest));
    let place = rest.split('/').next().unwrap_or_default();
    let from = place.rfind('@').map_or(0, |at| at + 1);
    let colon = if scheme.is_empty() { "" } else { "://" };
    format!("{scheme}{colon}{}", &rest[from..]).chars().take(2000).collect()
}

/// Whether a title is the one that Chrome gives a document before it hears its own: its address as a person reads it,
/// without `http://` and with some of its characters written out.
pub(crate) fn is_address(title: &str, url: &str) -> bool {
    let bare = url.strip_prefix("http://").unwrap_or(url);
    let place = bare.split_once("://").map_or(bare, |(_, place)| place);
    let is_host = place.find(['/', '?', '#']).is_some_and(|at| &place[at..] == "/");
    let bare = if is_host { &bare[..bare.len() - 1] } else { bare };
    let title = written_out(title);
    title == written_out(bare) || title == written_out(url)
}

/// An address where a character is the same whether it is escaped or not, but for one that separates its parts.
fn written_out(address: &str) -> Vec<u8> {
    let (bytes, mut written, mut at) = (address.as_bytes(), vec![], 0);
    while let Some(byte) = bytes.get(at) {
        let escaped = address.get(at + 1..at + 3).filter(|_| *byte == b'%');
        let escaped = escaped.filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()));
        let escaped = escaped.and_then(|digits| u8::from_str_radix(digits, 16).ok());
        if escaped.is_some_and(|byte| br"%/\?#&=;+:@".contains(&byte)) {
            // No text holds this byte.
            written.push(0xff);
        }
        written.push(escaped.unwrap_or(*byte));
        at += if escaped.is_some() { 3 } else { 1 };
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_that_is_the_address_is_none_of_the_page() {
        let cases = [
            ("127.0.0.1:1/health", "http://127.0.0.1:1/health", true),
            ("127.0.0.1:1/café bio 100%25", "http://127.0.0.1:1/caf%C3%A9%20bio%20100%25", true),
            ("127.0.0.1:1/?q=résumé C%3A%5CUsers", "http://127.0.0.1:1/?q=r%C3%A9sum%C3%A9%20C%3A%5CUsers", true),
            ("127.0.0.1:1", "http://127.0.0.1:1/", true),
            ("https://example.com", "https://example.com/", true),
            ("about:blank", "about:blank", true),
            // What separates its parts is another address once it is written out.
            (r"127.0.0.1:1/a\b", "http://127.0.0.1:1/a%5Cb", false),
            ("name:pass@127.0.0.1:1", "http://name%3Apass@127.0.0.1:1/", false),
            ("127.0.0.1:1/café bio 100%", "http://127.0.0.1:1/caf%C3%A9%20bio%20100%25", false),
            ("127.0.0.1:1/a/b", "http://127.0.0.1:1/a%2Fb", false),
            ("127.0.0.1:1/?a=1&b=2", "http://127.0.0.1:1/?a=1%26b=2", false),
            ("Restricted", "http://127.0.0.1:1/health", false),
        ];
        for (title, url, expected) in cases {
            assert_eq!(is_address(title, url), expected, "{title} at {url}");
        }
    }

    #[test]
    fn a_secret_is_known_by_its_name() {
        for name in [
            "Cookie",
            "set-cookie",
            "Authorization",
            "apiKey",
            "APIKeys",
            "x-apikey",
            "PHPSESSID",
            "accesstoken",
            "user[password]",
            "userPIN",
            "db_pass",
            "OAuth-Token",
            "x-csrf-token",
            "sessionId",
            "page_access_token",
            "password",
        ] {
            assert!(is_secret(name), "{name}");
        }
        for name in [
            "nextPageToken",
            "page_token",
            "next_token",
            "cursor",
            "author",
            "keyboard",
            "key",
            "id",
            "compass",
            "tokenizer",
            "",
        ] {
            assert!(!is_secret(name), "{name}");
        }
    }

    #[test]
    fn a_bare_address_holds_no_secret() {
        for (url, told) in [
            ("https://ada:pass@a.dev:80/x/y?token=1#z", "https://a.dev:80/x/y"),
            ("http://a.dev?u=me@b.c/d", "http://a.dev"),
            ("a.js", "a.js"),
        ] {
            assert_eq!(bare(url), told);
        }
    }

    #[test]
    fn a_body_never_tells_a_secret() {
        for (body, told) in [
            (
                r#"{"user":"ada","password":"hunter2","tokens":["a"]}"#,
                r#"{"user":"ada","password":"<hidden, 7 characters>","tokens":"<hidden, 5 characters>"}"#,
            ),
            (r#"{"sent":"{\"pin\":1234}"}"#, r#"{"sent":"{\"pin\":\"<hidden, 4 characters>\"}"}"#),
            ("user%5Bpassword%5D=a%26b&n=1", "user%5Bpassword%5D=<hidden, 3 characters>&n=1"),
            ("user=ada&token=abc", "user=ada&token=<hidden, 3 characters>"),
            (
                r#"<script>x = {"token": "a\"b", "n": 1}</script>"#,
                r#"<script>x = {"token":"<hidden, 4 characters>", "n": 1}</script>"#,
            ),
            ("{\"n\": 1, \"tokens\" : [\n  \"abc\",\n  \"de", "{\"n\": 1, \"tokens\" :\"<hidden, 16 characters>\""),
            (
                r#"[{"pin": 12}, {"pin": null, "at": "a:b"#,
                r#"[{"pin":"<hidden, 2 characters>"}, {"pin": null, "at": "a:b"#,
            ),
            ("https is = plain text", "https is = plain text"),
        ] {
            assert_eq!(masked_body(body), told);
        }
        assert_eq!(
            masked_address("https://a:b@c.d/e?api_key=xyz&q=1#f"),
            "https://c.d/e?api_key=<hidden, 3 characters>&q=1"
        );
    }
}
