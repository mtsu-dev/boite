//! What a value that comes from outside may be. Each type here reads only what follows its rule, and keeps it as the rule writes it: an
//! address without the page it was copied from, a list without its repeats.

use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::Value;
use std::net::{IpAddr, Ipv6Addr};

/// A whole number between two others.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Whole<const MIN: u32, const MAX: u32>(pub u32);

impl<'de, const MIN: u32, const MAX: u32> Deserialize<'de> for Whole<MIN, MAX> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let given = u32::deserialize(from).ok().filter(|given| (MIN..=MAX).contains(given));
        given.map(Self).ok_or_else(|| D::Error::custom(format!("expected a whole number between {MIN} and {MAX}")))
    }
}

/// A list of at most `MAX`, each once.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Items<T, const MAX: usize>(pub Vec<T>);

impl<T, const MAX: usize> Default for Items<T, MAX> {
    fn default() -> Self {
        Self(vec![])
    }
}

impl<'de, T: Deserialize<'de> + PartialEq, const MAX: usize> Deserialize<'de> for Items<T, MAX> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let given = Vec::deserialize(from)?;
        if given.len() > MAX {
            return Err(D::Error::custom(format!("expected at most {MAX} of them")));
        }
        Ok(Self(given.into_iter().fold(vec![], |mut once, one| {
            if !once.contains(&one) {
                once.push(one);
            }
            once
        })))
    }
}

/// `field?: T | null`, where absent and `null` do not say the same.
pub fn given<'de, T: Deserialize<'de>, D: Deserializer<'de>>(from: D) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(from).map(Some)
}

/// `field?: T`, which is a value when it is there at all.
pub fn here<'de, T: Deserialize<'de>, D: Deserializer<'de>>(from: D) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

/// `field?: unknown`, where `null` is a value like the others.
pub fn some<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(from).map(Some)
}

/// A text that is as good as none when nothing is written in it.
pub fn written<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let text = Option::<String>::deserialize(from)?;
    Ok(text.map(|text| text.trim().to_string()).filter(|text| !text.is_empty()))
}

/// One line for each kind of text: its name, what it has to be, and the rule that says how it is kept, if it is.
macro_rules! texts {
    ($($(#[$about:meta])* $name:ident, $expected:literal, $rule:expr;)*) => {$(
        $(#[$about])*
        #[derive(Clone, Debug, PartialEq, Serialize)]
        pub struct $name(pub String);

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                let rule: fn(&str) -> Option<String> = $rule;
                let kept = rule(String::deserialize(from)?.trim());
                kept.map(Self).ok_or_else(|| D::Error::custom(concat!("expected ", $expected)))
            }
        }
    )*};
}

texts! {
    /// An id that may be of nothing here.
    SomeId, "a nonempty id", |text| (!text.is_empty()).then(|| text.into());
    ProofHash, "16 to 128 URL-safe characters", |text| {
        let plain = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-');
        ((16..=128).contains(&text.len()) && text.chars().all(plain)).then(|| text.into())
    };
    Name, "1 to 200 characters on one line", |text| line(text, 200);
    Program, "the name or the path of a program, of 1 to 300 characters", |text| line(text, 300);
    /// As either system writes it: the machine that uses it has the last word.
    Folder, "an absolute folder path", |text| is_absolute(text).then_some(line(text, 4096)?);
    FolderName, "a folder name of 1 to 255 characters, without a slash", |text| {
        line(text, 255).filter(|name| !name.contains(['/', '\\']) && name != "." && name != "..")
    };
    /// Where the outside finds this machine. A page of it is refused: a link made from it would not open Boite.
    PublicOrigin, "an https address with nothing after its host", |text| {
        address(text, &["https"]).filter(|(_, rest)| matches!(*rest, "" | "/")).map(|(origin, _)| origin)
    };
    Origin, "an http or https address", |text| Some(address(text, &["http", "https"])?.0);
    /// What a core is called by others: the SHA-256 of its public key.
    MachineId, "the 64 hexadecimal digits that name a machine", |text| {
        let plain = |letter: u8| letter.is_ascii_digit() || (b'a'..=b'f').contains(&letter);
        (text.len() == 64 && text.bytes().all(plain)).then(|| text.into())
    };
    Service, "an http or https address without a password, a query or a fragment", |text| {
        let (origin, path) = address(text, &["http", "https"])?;
        (!path.contains(['?', '#'])).then(|| format!("{origin}{}", path.strip_suffix('/').unwrap_or(path)))
    };
    Dashboard, "an http or https address without a password or a query", |text| {
        let (origin, path) = address(text, &["http", "https"])?;
        (!path.contains('?')).then(|| origin + rooted(path).as_str())
    };
    Search, "an https address with {query} where the words go", |text| {
        let (origin, path) = address(text, &["https"])?;
        path.contains("{query}").then(|| origin + path)
    };
    Socket, "a ws:// or wss:// address without a password or a fragment, such as ws://192.0.2.10:8765/ws", |text| {
        let (origin, path) = address(text, &["ws", "wss"])?;
        (!path.contains('#')).then(|| origin + rooted(path).as_str())
    };
    Network, "an IP address or a range of them, such as 127.0.0.1 or 10.0.0.0/8", |text| {
        let (address, bits) = text.split_once('/').map_or((text, None), |(address, bits)| (address, Some(bits)));
        let most = if address.parse::<IpAddr>().ok()?.is_ipv4() { 32 } else { 128 };
        let is_range = |bits: &str| bits.parse::<u8>().is_ok_and(|bits| bits <= most);
        bits.is_none_or(is_range).then(|| text.to_lowercase())
    };
    /// A setting, a shortcut or a switch that one machine of a group keeps to itself. It may be one of a newer version.
    SyncKey, "a setting, keybinding:<command> or brain:<switch>", |text| {
        let name = text.strip_prefix("keybinding:").or(text.strip_prefix("brain:")).unwrap_or(text);
        let is_name = name.starts_with(|first: char| first.is_ascii_alphabetic()) && name.len() <= 80;
        let plain = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '.' | '-');
        (is_name && name.chars().all(plain)).then(|| text.into())
    };
    /// Whatever the case it is written in.
    AgentId, "the id of an agent, such as claude", |text| {
        let id = text.to_ascii_lowercase();
        let plain = |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit() || "._-".contains(letter);
        let is_id = id.len() <= 64 && id.starts_with(|first: char| first.is_ascii_alphanumeric());
        (is_id && id.chars().all(plain)).then_some(id)
    };
    ProfileId, "1 to 40 lowercase letters, digits and dashes, other than private", |text| {
        let plain = |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-';
        let is_id = (1..=40).contains(&text.len()) && !text.starts_with('-') && text != "private";
        (is_id && text.chars().all(plain)).then(|| text.into())
    };
    ProfileName, "a name of 1 to 40 characters, other than default and private", |text| {
        line(text, 40).filter(|name| !matches!(&*name.to_lowercase(), "default" | "private"))
    };
    UserAgent, "at most 8192 printable ASCII characters", |text| {
        (text.len() <= 8192 && text.chars().all(|letter| matches!(letter, ' '..='~'))).then(|| text.into())
    };
}

fn line(text: &str, most: usize) -> Option<String> {
    let is_one = (1..=most).contains(&text.chars().count()) && !text.contains(char::is_control);
    is_one.then(|| text.into())
}

fn is_absolute(path: &str) -> bool {
    let is_drive = matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic());
    path.starts_with('/') || path.starts_with("\\\\") || is_drive
}

fn rooted(path: &str) -> String {
    if path.starts_with('/') { path.into() } else { format!("/{path}") }
}

/// Cuts an address after its host, `https://boite.example:8443` and `/page`. The first half is written one way only.
fn address<'a>(text: &'a str, schemes: &[&str]) -> Option<(String, &'a str)> {
    let (scheme, rest) = text.split_once("://")?;
    let scheme = schemes.iter().find(|known| known.eq_ignore_ascii_case(scheme))?;
    let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = host.to_lowercase();
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) if !port.ends_with(']') => (name, Some(port.parse::<u16>().ok()?)),
        _ => (&*host, None),
    };
    let is_name = match name.strip_prefix('[').and_then(|name| name.strip_suffix(']')) {
        Some(ip) => ip.parse::<Ipv6Addr>().is_ok(),
        None => !name.is_empty() && name.chars().all(|letter| letter.is_alphanumeric() || matches!(letter, '-' | '.')),
    };
    let is_plain = is_name && text.len() <= 2048 && !path.contains(|letter: char| letter.is_control() || letter == ' ');
    let usual = if scheme.ends_with('s') { 443 } else { 80 };
    let port = port.filter(|port| *port != usual).map_or_else(String::new, |port| format!(":{port}"));
    is_plain.then(|| (format!("{scheme}://{name}{port}"), path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    fn kept<T: DeserializeOwned + Serialize>(given: Value) -> Option<Value> {
        serde_json::from_value::<T>(given).ok().map(|kept| json!(kept))
    }

    #[test]
    fn an_address_is_kept_as_its_rule_writes_it() {
        let public = |text: &str| kept::<PublicOrigin>(json!(text));
        assert_eq!(public(" https://Boite.Example:443/ "), Some(json!("https://boite.example")));
        for wrong in ["http://a.example", "https://a.example/page", "https://me:pw@a.example", "https://", "a.example"]
        {
            assert_eq!(public(wrong), None, "{wrong}");
        }
        assert_eq!(kept::<Origin>(json!("http://[::1]:5173/page?a=1")), Some(json!("http://[::1]:5173")));
        assert_eq!(kept::<Service>(json!("http://127.0.0.1:8317/v1/")), Some(json!("http://127.0.0.1:8317/v1")));
        assert_eq!(kept::<Dashboard>(json!("https://a.example#/keys")), Some(json!("https://a.example/#/keys")));
        assert_eq!(kept::<Socket>(json!("ws://a.example")), Some(json!("ws://a.example/")));
        assert_eq!(kept::<Socket>(json!("ws://a.example:99999")), None);
    }

    #[test]
    fn a_value_outside_its_rule_is_not_read() {
        let network = |text: &str| kept::<Network>(json!(text)).is_some();
        assert!(network("10.0.0.0/8") && network("::1") && network("FE80::/10"));
        assert!(!network("10.0.0.0/33") && !network("10.0.0") && !network("a.example"));
        assert!(kept::<Folder>(json!(r"D:\work")).is_some() && kept::<Folder>(json!("work")).is_none());
        assert_eq!(kept::<Items<Name, 2>>(json!([" a", "a"])), Some(json!(["a"])));
        assert_eq!(kept::<Items<Name, 2>>(json!(["a", "b", "c"])), None);
        assert_eq!(kept::<Whole<1, 24>>(json!(1.5)), None);
        assert_eq!(kept::<Whole<1, 24>>(json!(25)), None);
    }
}
