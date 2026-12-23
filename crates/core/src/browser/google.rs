//! What a page of Google shows of an OAuth client. A mochi makes one for its mail in this browser, and neither its
//! secret nor its id is for an agent.

use crate::error::Result;
use api::browser::Reply;

const SECRET: &str = "GOCSPX-";
const DOMAIN: &str = ".apps.googleusercontent.com";
const HOSTS: [&str; 2] = ["console.cloud.google.com", "console.developers.google.com"];

/// Where a secret is shown, once.
pub fn is_console(url: &str) -> bool {
    let host =
        url.split_once("://").map_or("", |(_, rest)| rest.split(['/', '?', '#', ':']).next().unwrap_or_default());
    HOSTS.iter().any(|known| host.eq_ignore_ascii_case(known))
}

pub fn holds_client(text: &str) -> bool {
    secret(text).is_some() || id(text).is_some()
}

/// What an agent is told of a page, without any of it. No mark of JSON is in what is taken out.
pub fn without_client(told: Reply) -> Result<Reply> {
    let text = serde_json::to_string(&told)?;
    if holds_client(&text) { Ok(serde_json::from_str(&masked(&text))?) } else { Ok(told) }
}

/// The text without any of it.
pub fn masked(text: &str) -> String {
    let (mut all, mut rest) = (String::new(), text);
    loop {
        let found = [(secret(rest), "[redacted client secret]"), (id(rest), "[redacted client ID]")];
        let first = found.into_iter().filter_map(|(place, instead)| Some((place?, instead))).min();
        let Some(((from, to), instead)) = first else { return all + rest };
        all += &rest[..from];
        all += instead;
        rest = &rest[to..];
    }
}

/// Where the first secret begins and ends. A mention of how they begin is none.
fn secret(text: &str) -> Option<(usize, usize)> {
    text.match_indices(SECRET).find_map(|(from, mark)| {
        let start = from + mark.len();
        let is_of_it = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
        let length = text.as_bytes()[start..].iter().take_while(|byte| is_of_it(byte)).count();
        (length >= 8).then_some((from, start + length))
    })
}

/// The same for an id: `<digits>-<small letters and digits>` before the domain that they all have.
fn id(text: &str) -> Option<(usize, usize)> {
    text.match_indices(DOMAIN).find_map(|(at, domain)| {
        let bytes = &text.as_bytes()[..at];
        let name = bytes.iter().rev().take_while(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()).count();
        let before = bytes[..at - name].strip_suffix(b"-")?;
        let digits = before.iter().rev().take_while(|byte| byte.is_ascii_digit()).count();
        ((8..=64).contains(&name) && digits >= 4).then_some((before.len() - digits.min(40), at + domain.len()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_is_masked_and_a_mention_of_one_is_not() {
        for (text, expected) in [
            (r#"{"client_secret":"GOCSPX-abcDEF12_3-x"}"#, r#"{"client_secret":"[redacted client secret]"}"#),
            ("GOCSPX-... then GOCSPX-abcdefgh.", "GOCSPX-... then [redacted client secret]."),
            (
                "client_secret_123456-abcdefgh1.apps.googleusercontent.com.json",
                "client_secret_[redacted client ID].json",
            ),
            (
                "\u{e9} 1234-abcdefgh.apps.googleusercontent.com GOCSPX-12345678",
                "\u{e9} [redacted client ID] [redacted client secret]",
            ),
            ("GOCSPX-abc, a.apps.googleusercontent.com", "GOCSPX-abc, a.apps.googleusercontent.com"),
        ] {
            assert_eq!(masked(text), expected);
            assert_eq!(holds_client(text), text != expected, "{text}");
        }
    }

    #[test]
    fn the_console_is_known_by_its_host() {
        assert!(is_console("https://console.cloud.google.com/auth/clients?project=x"));
        assert!(is_console("https://CONSOLE.developers.google.com:443"));
        for other in
            ["https://console.cloud.google.com.evil.invalid/", "https://a.invalid/console.cloud.google.com", ""]
        {
            assert!(!is_console(other), "{other}");
        }
    }
}
