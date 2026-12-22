//! The steps of a sign-in at the desk that was [found](super::discover) for an MCP server, as its specification of
//! 2025-11-25 wants them: each one is made of what the last one answered, and nothing is kept here.

use super::discover::{Desk, Found, sealed};
use crate::{
    error::{Result, refuse},
    token, web,
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD as BASE64, BASE64_URL_SAFE_NO_PAD as BASE64_URL},
};
use hyper::{
    HeaderMap, Request,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// It gives a token that can be renewed only to who asks for it in its own words.
const GOOGLE: &str = "https://accounts.google.com";
/// What a value in an address or a form keeps as it is.
const PLAIN: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// Boite, as one [desk](Desk) knows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    pub auth_method: Method,
    pub source: Source,
    /// The only address that a client which registered itself comes back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_uri: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    None,
    ClientSecretBasic,
    ClientSecretPost,
}

/// Who made a client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// It is in what the person saved about the server.
    Preset,
    User,
    /// Boite registered itself.
    Dcr,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

/// How a client says who it is there, if there is a way that both know.
pub fn method(desk: &Desk, has_secret: bool) -> Option<Method> {
    let takes = |name: &str| desk.methods.as_ref().is_none_or(|all| all.iter().any(|one| one == name));
    match has_secret {
        false => takes("none").then_some(Method::None),
        true if takes("client_secret_basic") => Some(Method::ClientSecretBasic),
        true => takes("client_secret_post").then_some(Method::ClientSecretPost),
    }
}

/// Boite registers itself, for one address to come back to.
pub async fn register(desk: &Desk, redirect: &str) -> Result<Option<Client>> {
    let Some(address) = &desk.register else { return Ok(None) };
    let Some(way) = method(desk, false).or_else(|| method(desk, true)) else {
        refuse!("{} knows no way for Boite to say who it is.", desk.issuer);
    };
    let asked = json!({
        "client_name": "Boite",
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": way,
        "application_type": "native",
    });
    let request = Request::post(address).header(ACCEPT, "application/json").header(CONTENT_TYPE, "application/json");
    let answer = web::send(request.body(asked.to_string().into_bytes())?).await?;
    let said = serde_json::from_slice::<Value>(answer.body()).unwrap_or_default();
    if !answer.status().is_success() {
        refuse!("{} does not register Boite: {}.", desk.issuer, code(&said).unwrap_or(answer.status().as_str()));
    }
    let text = |field: &str| said[field].as_str().filter(|text| !text.is_empty()).map(str::to_string);
    let auth_method = serde_json::from_value(said["token_endpoint_auth_method"].clone()).unwrap_or(way);
    let client_secret = text("client_secret").filter(|_| auth_method != Method::None);
    let Some(client_id) = text("client_id").filter(|_| client_secret.is_some() || auth_method == Method::None) else {
        refuse!("{} registered Boite without telling it as whom.", desk.issuer);
    };
    let redirect_uri = Some(redirect.into());
    Ok(Some(Client { client_id, client_secret, auth_method, source: Source::Dcr, redirect_uri }))
}

/// The word of a server for what went wrong. Its sentences are not repeated.
fn code(said: &Value) -> Option<&str> {
    let is_word = |code: &&str| {
        (1..=64).contains(&code.len())
            && code.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
    };
    said["error"].as_str().filter(is_word)
}

/// A secret, and what may be shown of it.
pub fn pkce() -> (String, String) {
    let verifier = token::new();
    let shown = BASE64_URL.encode(Sha256::digest(&verifier));
    (verifier, shown)
}

fn form(fields: &[(&str, &str)]) -> String {
    let field = |(name, value): &(&str, &str)| format!("{name}={}", utf8_percent_encode(value, PLAIN));
    fields.iter().map(field).collect::<Vec<_>>().join("&")
}

/// The page where the person signs in.
pub fn page(found: &Found, client: &str, redirect: &str, state: &str, shown: &str, scope: Option<&str>) -> String {
    let mut fields = vec![
        ("response_type", "code"),
        ("client_id", client),
        ("redirect_uri", redirect),
        ("code_challenge", shown),
        ("code_challenge_method", "S256"),
        ("state", state),
        ("resource", &found.resource),
    ];
    fields.extend(scope.map(|scope| ("scope", scope)));
    if found.desk.issuer.trim_end_matches('/') == GOOGLE {
        fields.extend([("access_type", "offline"), ("prompt", "consent")]);
    }
    let with = if found.desk.page.contains('?') { '&' } else { '?' };
    format!("{}{with}{}", found.desk.page, form(&fields))
}

/// What an address says after its question mark. The first value of a name is the one.
pub fn query(address: &str) -> BTreeMap<String, String> {
    let query = address.split_once('?').map_or("", |(_, query)| query);
    let query = query.split('#').next().unwrap_or_default();
    let plain = |text: &str| percent_decode_str(&text.replace('+', " ")).decode_utf8_lossy().into_owned();
    let mut fields = BTreeMap::new();
    for (name, value) in query.split('&').filter_map(|field| field.split_once('=')) {
        fields.entry(plain(name)).or_insert_with(|| plain(value));
    }
    fields
}

/// The code in the address a sign-in came back to, whose `state` is known to be right.
pub fn returned(fields: &BTreeMap<String, String>, desk: &Desk) -> Result<String> {
    let says = fields.get("iss").map(|issuer| *issuer == desk.issuer);
    if !says.unwrap_or(!desk.signs) {
        refuse!("The page that came back is not the one of {}.", desk.issuer);
    }
    if let Some(error) = fields.get("error") {
        let error = json!({ "error": error });
        refuse!("The sign-in did not go through: {}.", code(&error).unwrap_or("it was refused"));
    }
    match fields.get("code") {
        Some(code) if !code.is_empty() => Ok(code.clone()),
        _ => refuse!("The page came back without a code."),
    }
}

/// A request in the name of a client.
fn request(address: &str, client: &Client, fields: &[(&str, &str)]) -> Result<Request<Vec<u8>>> {
    let mut fields = fields.to_vec();
    let mut headers = HeaderMap::new();
    let secret = client.client_secret.as_deref();
    match (client.auth_method, secret) {
        (Method::ClientSecretBasic, Some(secret)) => {
            let plain = |text| utf8_percent_encode(text, PLAIN).to_string();
            let both = BASE64.encode(format!("{}:{}", plain(&client.client_id), plain(secret)));
            headers
                .insert(AUTHORIZATION, HeaderValue::from_str(&format!("Basic {both}")).map_err(anyhow::Error::from)?);
        }
        (Method::ClientSecretPost, Some(secret)) => {
            fields.extend([("client_id", &*client.client_id), ("client_secret", secret)]);
        }
        _ => fields.push(("client_id", &client.client_id)),
    }
    let mut request = Request::post(address)
        .header(ACCEPT, "application/json")
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form(&fields).into_bytes())?;
    request.headers_mut().extend(headers);
    Ok(request)
}

/// Why there are no tokens: the word of the server for it.
pub struct Refusal(pub String);

impl Refusal {
    /// Whether the person has to sign in again.
    pub fn is_final(&self) -> bool {
        ["invalid_grant", "invalid_client", "unauthorized_client"].contains(&&*self.0)
    }
}

/// Asks for tokens, with the code of a sign-in or with what renews them.
pub async fn tokens(
    address: &str,
    client: &Client,
    fields: &[(&str, &str)],
    now: i64,
) -> Result<std::result::Result<Tokens, Refusal>> {
    sealed(address, "The address of the tokens")?;
    let answer = web::send(request(address, client, fields)?).await?;
    let said = serde_json::from_slice::<Value>(answer.body()).unwrap_or_default();
    if !answer.status().is_success() {
        return Ok(Err(Refusal(code(&said).unwrap_or(answer.status().as_str()).into())));
    }
    Ok(Ok(granted(&said, now)?))
}

fn granted(said: &Value, now: i64) -> Result<Tokens> {
    let access = said["access_token"].as_str().unwrap_or_default();
    let is_bearer = said["token_type"].as_str().is_none_or(|kind| kind.eq_ignore_ascii_case("bearer"));
    if access.is_empty() || !access.bytes().all(|byte| byte.is_ascii_graphic()) || !is_bearer {
        refuse!("The answer to the sign-in has no token that Boite can use.");
    }
    Ok(Tokens {
        access_token: access.into(),
        refresh_token: said["refresh_token"].as_str().filter(|token| !token.is_empty()).map(str::to_string),
        expires_at: said["expires_in"].as_f64().filter(|time| *time > 0.0).map(|time| now + (time * 1000.0) as i64),
    })
}

/// Has a token be good for nothing. A server that does not listen leaves it to end by itself.
pub async fn revoke(address: String, client: Client, token: String) {
    if let Ok(request) = request(&address, &client, &[("token", &token)]) {
        let _ = web::send(request).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_comes_back_with_a_code_or_a_reason() {
        let desk = |signs| Desk {
            issuer: "https://in.example".into(),
            page: String::new(),
            tokens: String::new(),
            register: None,
            revoke: None,
            methods: None,
            scopes: vec![],
            signs,
        };
        let cases = [
            ("?code=a%2Fb&state=s", false, Some("a/b")),
            ("?code=a", true, None),
            ("?code=a&iss=https%3A%2F%2Fin.example", true, Some("a")),
            ("?code=a&iss=https%3A%2F%2Fout.example", false, None),
            ("?error=access_denied&code=a", false, None),
            ("?state=s", false, None),
        ];
        for (address, signs, wanted) in cases {
            let code = returned(&query(address), &desk(signs)).ok();
            assert_eq!(code.as_deref(), wanted, "{address}");
        }
    }
}
