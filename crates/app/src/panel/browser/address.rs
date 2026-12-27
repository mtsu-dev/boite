//! What a person writes where an address goes: one, or words to search for.

use crate::store::Store;
use api::policy;
use std::net::Ipv4Addr;

/// Where words are searched for, unless a policy of the machine says another place.
const SEARCH: &str = "https://www.google.com/search?q={query}";

/// That of this machine, with `{query}` in the place of the words.
pub fn search(store: &Store) -> &str {
    let policy = store.facts.known::<policy::Get>().filter(|policy| policy.present);
    let named = policy.and_then(|policy| policy.values.get("agentBrowser")?.get("searchUrl")?.as_str());
    named.unwrap_or(SEARCH)
}

/// The address to open, or nothing when what is written names what is no page. Words are looked for by `search`.
pub fn read(written: &str, search: &str) -> Option<String> {
    let text = written.trim();
    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|one| one.is_ascii_digit()) => name,
        _ => host,
    };
    let named = name.contains('.')
        && name
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|one| one.is_alphanumeric() || matches!(one, '-' | '_')));
    let local = matches!(name.to_lowercase().as_str(), "localhost" | "[::1]")
        || name.parse::<Ipv4Addr>().is_ok_and(|address| address.is_loopback());
    if text.is_empty() {
        None
    } else if local {
        Some(format!("http://{text}"))
    } else if named {
        Some(format!("https://{text}"))
    } else if ["http://", "https://"].iter().any(|scheme| text.to_lowercase().starts_with(scheme)) {
        text.contains("://").then(|| text.replace(' ', "%20")).filter(|_| !text.ends_with("://"))
    } else if text.split_once(':').is_some_and(|(scheme, rest)| is_scheme(scheme) && !rest.contains(' ')) {
        None
    } else {
        Some(search.replace("{query}", &encoded(text)))
    }
}

fn is_scheme(text: &str) -> bool {
    text.starts_with(|one: char| one.is_ascii_alphabetic())
        && text.chars().all(|one| one.is_ascii_alphanumeric() || matches!(one, '+' | '-' | '.'))
}

fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut all, byte| {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => all.push(byte.into()),
            _ => all += &format!("%{byte:02X}"),
        }
        all
    })
}

/// The site of an address.
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() { url } else { host }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_an_address_or_words() {
        for (written, opened) in [
            (" bikes.example/map ", Some("https://bikes.example/map")),
            ("localhost:3000/a?b", Some("http://localhost:3000/a?b")),
            ("127.0.0.1:80", Some("http://127.0.0.1:80")),
            ("http://bikes.example", Some("http://bikes.example")),
            ("two bikes & more", Some("https://www.google.com/search?q=two%20bikes%20%26%20more")),
            ("file:///etc/hosts", None),
            ("javascript:alert(1)", None),
            ("https://", None),
            ("", None),
        ] {
            assert_eq!(read(written, SEARCH).as_deref(), opened, "{written}");
        }
        let own = read("two bikes", "https://find.example/?q={query}&safe=1");
        assert_eq!(own.as_deref(), Some("https://find.example/?q=two%20bikes&safe=1"));
        assert_eq!(host("https://bikes.example:81/map"), "bikes.example:81");
        assert_eq!(host("about:blank"), "about:blank");
    }
}
