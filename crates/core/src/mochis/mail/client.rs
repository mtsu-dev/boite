//! The OAuth client that a person makes at Google for the Gmail server. Nothing said here has a value of it.

use crate::error::{Error, Result, refuse};
use api::mails::Pasted;
use serde::Deserialize;
use serde_json::{from_slice, json};

const DOMAIN: &str = ".apps.googleusercontent.com";

/// What Google gives to download: a client for the web, or for a desktop.
#[derive(Deserialize)]
struct File {
    web: Option<Told>,
    installed: Option<Told>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Told {
    client_id: String,
    client_secret: String,
}

/// A client as Google shows one, whoever copied it.
pub fn checked(client: &Pasted) -> Result<Pasted> {
    let (id, secret) = (client.client_id.trim(), client.client_secret.trim());
    // A form shows both in one place, and reads in the sentence which one it is.
    let wrong = |why: String| Err(Error::Because(why, json!({ "field": "client" })));
    if !is_id(id) {
        return wrong(format!("client.clientId: expected the client ID Google shows, ending in {DOMAIN}"));
    }
    if !(8..=256).contains(&secret.len()) || !secret.bytes().all(|byte| byte.is_ascii_graphic()) {
        return wrong("client.clientSecret: expected the client secret Google shows with it".into());
    }
    Ok(Pasted { client_id: id.into(), client_secret: secret.into() })
}

fn is_id(id: &str) -> bool {
    let Some((number, name)) = id.strip_suffix(DOMAIN).and_then(|start| start.split_once('-')) else { return false };
    (4..=40).contains(&number.len())
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && (8..=64).contains(&name.len())
        && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

pub fn read(file: &[u8]) -> Result<Pasted> {
    let Ok(File { web, installed }) = from_slice::<File>(file) else {
        refuse!("the download is not a JSON file: expected the client file Google's console downloads (Download JSON)");
    };
    let Some(Told { client_id, client_secret }) = web.or(installed) else {
        refuse!(
            "the download is not an OAuth client file: expected the JSON of a Google OAuth client of type Web application"
        );
    };
    checked(&Pasted { client_id, client_secret })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "1234567890-abcdefgh12345678.apps.googleusercontent.com";

    #[test]
    fn a_client_is_read_from_what_google_gives() {
        for kind in ["web", "installed"] {
            let file = format!(r#"{{"{kind}":{{"client_id":"{ID}","client_secret":"GOCSPX-of-a-test"}}}}"#);
            let client = read(file.as_bytes()).unwrap();
            assert_eq!((&*client.client_id, &*client.client_secret), (ID, "GOCSPX-of-a-test"));
        }
    }

    #[test]
    fn what_is_no_client_is_refused_without_its_values() {
        let long = "x".repeat(300);
        let cases = [
            ("not JSON".to_string(), "not a JSON file"),
            (r#"{"other":{}}"#.into(), "not an OAuth client file"),
            (r#"{"web":{"client_id":"GOCSPX-turned","client_secret":"round"}}"#.into(), "client.clientId"),
            (format!(r#"{{"web":{{"client_id":"{ID}","client_secret":"{long}"}}}}"#), "client.clientSecret"),
        ];
        for (file, why) in cases {
            let said = read(file.as_bytes()).err().unwrap().problem().message;
            assert!(said.contains(why), "{said}");
            assert!(!said.contains("turned") && !said.contains(&long), "{said}");
        }
    }
}
