//! What Google's console shows of an OAuth client: its secret is told once, and an agent that reads it has it for good.
//! No answer carries one, and no picture is taken of the console.

use crate::error::{Error, Result, refuse};
use api::browser::Reply;
use serde_json::Value;
use url::Url;

const SECRET: &str = "GOCSPX-";
const CLIENT: &str = ".apps.googleusercontent.com";

/// The answer of a command, or why it failed, with no client in it.
pub fn plain(done: Result<Reply>) -> Result<Reply> {
    let mut reply = done.map_err(|error| match error {
        Error::Refused(why) => Error::Refused(hidden(why)),
        other => other,
    })?;
    if let Some(value) = &mut reply.value {
        hide(value);
    }
    let error = reply.recording.iter_mut().filter_map(|recording| recording.error.as_mut());
    let files = reply.downloads.iter_mut().flat_map(|download| [&mut download.name, &mut download.url]);
    for text in error.chain(files).chain(&mut reply.url).chain(&mut reply.title) {
        *text = hidden(std::mem::take(text));
    }
    Ok(reply)
}

fn hide(value: &mut Value) {
    match value {
        Value::String(text) => *text = hidden(std::mem::take(text)),
        Value::Array(list) => list.iter_mut().for_each(hide),
        Value::Object(fields) => fields.values_mut().for_each(hide),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn hidden(mut text: String) -> String {
    while let Some((at, end)) = secret(text.as_bytes()) {
        text.replace_range(at..end, "[redacted client secret]");
    }
    while let Some((at, end)) = client(&text) {
        text.replace_range(at..end, "[redacted client ID]");
    }
    text
}

/// Whether a file holds a client, which no agent reads then.
pub fn holds_client(file: &[u8]) -> bool {
    secret(file).is_some() || client(&String::from_utf8_lossy(file)).is_some()
}

fn secret(text: &[u8]) -> Option<(usize, usize)> {
    let mut places = text.windows(SECRET.len()).enumerate().filter(|(_, window)| *window == SECRET.as_bytes());
    places.find_map(|(at, _)| {
        let rest = &text[at + SECRET.len()..];
        let length = rest.iter().take_while(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(byte)).count();
        (length >= 8).then_some((at, at + SECRET.len() + length))
    })
}

/// `1234-abcdefgh.apps.googleusercontent.com`.
fn client(text: &str) -> Option<(usize, usize)> {
    let run = |text: &str, is: fn(&u8) -> bool| text.bytes().rev().take_while(is).count();
    text.match_indices(CLIENT).find_map(|(at, _)| {
        let name = run(&text[..at], |byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
        let before = text[..at - name].strip_suffix('-').filter(|_| (8..=64).contains(&name))?;
        let number = run(before, u8::is_ascii_digit).min(40);
        (number >= 4).then_some((before.len() - number, at + CLIENT.len()))
    })
}

pub fn is_console(url: &str) -> bool {
    let url = Url::parse(url).ok();
    let host = url.as_ref().and_then(Url::host_str).unwrap_or_default();
    ["console.cloud.google.com", "console.developers.google.com"].contains(&host.trim_end_matches('.'))
}

pub fn refuse_picture(url: &str) -> Result<()> {
    if is_console(url) {
        refuse!(
            "screenshots and recordings of Google Cloud console pages are off, as they can show an OAuth client secret; \
             read the page with browser snapshot"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_is_hidden_and_a_mention_of_one_is_not() {
        let id = "1234567-abcdefgh12.apps.googleusercontent.com";
        for (said, told) in [
            ("GOCSPX-abcDEF12_3-x, then".to_string(), "[redacted client secret], then"),
            (format!("GOCSPX-abc id {id}/"), "GOCSPX-abc id [redacted client ID]/"),
            (format!("é{id} GOCSPX-12345678"), "é[redacted client ID] [redacted client secret]"),
            ("a secret begins with GOCSPX-".into(), "a secret begins with GOCSPX-"),
            ("x-abcdefgh.apps.googleusercontent.com".into(), "x-abcdefgh.apps.googleusercontent.com"),
        ] {
            assert_eq!(hidden(said.clone()), told);
            assert_eq!(holds_client(said.as_bytes()), said != told);
        }
    }

    #[test]
    fn a_console_is_known_however_its_address_is_written() {
        for (url, is) in [
            ("https://console.cloud.google.com/auth", true),
            ("https://Console.Developers.Google.com:443", true),
            ("https://someone:word@console.cloud.google.com/", true),
            ("https://console.cloud.google.com./", true),
            ("https://example.com/console.cloud.google.com", false),
            ("https://console.cloud.google.com@example.com/", false),
            ("about:blank", false),
        ] {
            assert_eq!(is_console(url), is, "{url}");
        }
    }
}
