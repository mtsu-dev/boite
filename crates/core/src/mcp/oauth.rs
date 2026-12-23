//! The steps of a sign-in at the desk that was [found](super::discover) for an MCP server, as its specification of
//! 2025-11-25 wants them: each one is made of what the last one answered, and nothing is kept here.

use super::discover::{Desk, Found, ask, sealed};
use crate::{
    error::{Result, refuse},
    token, web,
    words::escaped,
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD as BASE64, BASE64_URL_SAFE_NO_PAD as BASE64_URL},
};
use bytes::Bytes;
use hyper::{
    HeaderMap, Request, Response,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::{self, Display, Formatter},
    time::Duration,
};
use tokio::time::timeout;

/// It gives a token that can be renewed only to who asks for it in its own words.
const GOOGLE: &str = "https://accounts.google.com";
/// The longest code or token.
const LONGEST: usize = 16 << 10;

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
        refuse!("The authorization server offers no client authentication Boite supports");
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
    let answer = ask(request.body(asked.to_string().into_bytes())?, "the registration endpoint").await?;
    let said = match read(&answer) {
        Ok(said) => said,
        Err(refusal) => refuse!("The authorization server refused Boite's registration ({refusal})"),
    };
    let text = |field: &str| said[field].as_str().filter(|text| (1..=2048).contains(&text.len())).map(str::to_string);
    let auth_method = serde_json::from_value(said["token_endpoint_auth_method"].clone()).unwrap_or(way);
    let client_secret = text("client_secret");
    let Some(client_id) = text("client_id") else { refuse!("The registration returned no client ID") };
    if auth_method != Method::None && client_secret.is_none() {
        refuse!("The registration returned no client secret for a confidential client");
    }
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
    let field = |(name, value): &(&str, &str)| format!("{name}={}", escaped(value));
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
        refuse!("The sign-in page came back from another authorization server");
    }
    if let Some(error) = fields.get("error") {
        let error = json!({ "error": error });
        let code = code(&error).map(|code| format!(" ({code})")).unwrap_or_default();
        refuse!("The sign-in did not complete{code}");
    }
    match fields.get("code") {
        Some(code) if (1..=LONGEST).contains(&code.len()) => Ok(code.clone()),
        _ => refuse!("The sign-in page came back without a code"),
    }
}

/// A request in the name of a client.
fn request(address: &str, client: &Client, fields: &[(&str, &str)]) -> Result<Request<Vec<u8>>> {
    let mut fields = fields.to_vec();
    let mut headers = HeaderMap::new();
    let secret = client.client_secret.as_deref();
    match (client.auth_method, secret) {
        (Method::ClientSecretBasic, Some(secret)) => {
            let both = BASE64.encode(format!("{}:{}", escaped(&client.client_id), escaped(secret)));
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

/// What a server says instead of an answer: its word for it, or its status.
#[derive(Debug)]
pub struct Refusal(String);

impl Display for Refusal {
    fn fmt(&self, to: &mut Formatter<'_>) -> fmt::Result {
        to.write_str(&self.0)
    }
}

impl Refusal {
    /// Whether the person has to sign in again.
    pub fn is_final(&self) -> bool {
        ["invalid_grant", "invalid_client", "unauthorized_client"].contains(&&*self.0)
    }
}

/// The JSON of an answer.
fn read(answer: &Response<Bytes>) -> std::result::Result<Value, Refusal> {
    let said = serde_json::from_slice::<Value>(answer.body()).unwrap_or_default();
    if answer.status().is_success() && said.is_object() {
        return Ok(said);
    }
    Err(Refusal(code(&said).map_or_else(|| format!("HTTP {}", answer.status().as_u16()), str::to_string)))
}

/// Asks for tokens, with the code of a sign-in or with what renews them.
pub async fn tokens(
    address: &str,
    client: &Client,
    fields: &[(&str, &str)],
    now: i64,
) -> Result<std::result::Result<Tokens, Refusal>> {
    sealed(address, "token endpoint")?;
    match read(&ask(request(address, client, fields)?, "the token endpoint").await?) {
        Ok(said) => Ok(Ok(granted(&said, now)?)),
        Err(refusal) => Ok(Err(refusal)),
    }
}

fn granted(said: &Value, now: i64) -> Result<Tokens> {
    let access = said["access_token"].as_str().unwrap_or_default();
    if !(1..=LONGEST).contains(&access.len()) || !access.bytes().all(|byte| byte.is_ascii_graphic()) {
        refuse!("The authorization server returned no usable access token");
    }
    let is_bearer = |kind: &Value| kind.as_str().is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"));
    if !said.get("token_type").is_none_or(is_bearer) {
        refuse!("The authorization server returned a token type other than Bearer");
    }
    Ok(Tokens {
        access_token: access.into(),
        refresh_token: said["refresh_token"]
            .as_str()
            .filter(|token| (1..=LONGEST).contains(&token.len()))
            .map(str::to_string),
        expires_at: said["expires_in"].as_f64().filter(|time| *time > 0.0).map(|time| now + (time * 1000.0) as i64),
    })
}

/// Has a token be good for nothing. A server that does not listen leaves it to end by itself.
pub async fn revoke(address: &str, client: &Client, token: &str, kind: &str) {
    if let Ok(request) = request(address, client, &[("token", token), ("token_type_hint", kind)]) {
        let _ = timeout(Duration::from_secs(5), web::open(request)).await;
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
