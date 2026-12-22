//! The steps of a sign-in at an MCP server, as its specification of 2025-11-25 wants them: each one is made of what the
//! last one answered, and nothing is kept here.

use super::check::is_sealed;
use crate::{
    error::{Result, refuse},
    token, update, web,
};
use base64::{Engine, prelude::BASE64_STANDARD as BASE64, prelude::BASE64_URL_SAFE_NO_PAD as BASE64_URL};
use hyper::{
    HeaderMap, Request, Uri,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue, WWW_AUTHENTICATE},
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

/// Where to sign in, and for what.
#[derive(Clone, Debug)]
pub struct Found {
    /// What the tokens are for, as the server calls itself.
    pub resource: String,
    pub desk: Desk,
    /// What the server wants asked for.
    pub scope: Option<String>,
}

/// The server that signs people in.
#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    pub issuer: String,
    pub page: String,
    pub tokens: String,
    pub register: Option<String>,
    pub revoke: Option<String>,
    /// How it lets a client say who it is. `None` when it does not tell.
    pub methods: Option<Vec<String>>,
    pub scopes: Vec<String>,
    /// It always says who it is when it sends the person back.
    pub signs: bool,
}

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

/// What a server says when it lets nobody in.
#[derive(Debug, Default, PartialEq)]
pub struct Challenge {
    pub metadata: Option<String>,
    pub scope: Option<String>,
    pub error: Option<String>,
}

/// Asks a server where one signs in: it says so when it refuses, else in a document at an address everybody knows.
pub async fn discover(url: &str) -> Result<Found> {
    let target = sealed(url, "The address of the server")?;
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": super::link::VERSIONS[0], "capabilities": {},
        "clientInfo": { "name": "Boite", "version": *update::VERSION } } });
    let hello = Request::post(url)
        .header(ACCEPT, "application/json, text/event-stream")
        .header(CONTENT_TYPE, "application/json")
        .body(hello.to_string().into_bytes())?;
    let answer = web::send(hello).await?;
    let refused = if answer.status() == 401 { challenge(answer.headers()) } else { Challenge::default() };
    let mut described = None;
    for address in refused.metadata.into_iter().chain(well_known(&target, "oauth-protected-resource")) {
        sealed(&address, "The address of what describes the server")?;
        if let Some(document) = document(&address).await? {
            described = Some(resource(&target, &document)?);
            break;
        }
    }
    let origin = origin(&target);
    // One that says nothing is as old as the first specification: it signs people in itself.
    let is_old = described.is_none();
    let (name, issuer, scopes) = described.unwrap_or_else(|| {
        let bare = target.path() == "/" && target.query().is_none();
        (if bare { origin.clone() } else { url.to_string() }, origin, None)
    });
    let host = sealed(&issuer, "The address where one signs in")?;
    for address in desks(&host) {
        if let Some(document) = document(&address).await? {
            return Ok(Found {
                resource: name,
                desk: desk(&issuer, is_old, &document)?,
                scope: refused.scope.or(scopes),
            });
        }
    }
    refuse!("{} does not say how one signs in there.", host.authority().map_or("", |host| host.as_str()))
}

/// The JSON at an address, if there is some.
async fn document(address: &str) -> Result<Option<Value>> {
    let answer = web::send(Request::get(address).header(ACCEPT, "application/json").body(vec![])?).await?;
    let found = answer.status().is_success().then(|| serde_json::from_slice::<Value>(answer.body()).ok());
    Ok(found.flatten().filter(Value::is_object))
}

/// An address that nobody can listen to.
fn sealed(address: &str, what: &str) -> Result<Uri> {
    match address.parse::<Uri>() {
        Ok(uri) if is_sealed(address) && !uri.authority().is_some_and(|host| host.as_str().contains('@')) => Ok(uri),
        _ => refuse!("{what} is not an HTTPS address."),
    }
}

fn origin(uri: &Uri) -> String {
    let host = uri.authority().map_or("", |host| host.as_str());
    format!("{}://{host}", uri.scheme_str().unwrap_or("https"))
}

/// Where a document about an address is: for its path, then for all of its host.
fn well_known(uri: &Uri, name: &str) -> Vec<String> {
    let (root, path) = (format!("{}/.well-known/{name}", origin(uri)), uri.path().trim_end_matches('/'));
    if path.is_empty() { vec![root] } else { vec![format!("{root}{path}"), root] }
}

fn desks(issuer: &Uri) -> Vec<String> {
    let (origin, path) = (origin(issuer), issuer.path().trim_end_matches('/'));
    let mut all = vec![format!("{origin}/.well-known/oauth-authorization-server{path}")];
    all.push(format!("{origin}/.well-known/openid-configuration{path}"));
    if !path.is_empty() {
        all.push(format!("{origin}{path}/.well-known/openid-configuration"));
    }
    all
}

/// What the `Bearer` part of a refusal says.
pub fn challenge(headers: &HeaderMap) -> Challenge {
    let mut said = Challenge::default();
    for header in headers.get_all(WWW_AUTHENTICATE).iter().filter_map(|header| header.to_str().ok()) {
        let lower = header.to_ascii_lowercase();
        let starts = |at: &usize| *at == 0 || header[..*at].trim_end().ends_with(',');
        let Some(at) = lower.match_indices("bearer").map(|(at, _)| at).find(starts) else { continue };
        let mut rest = &header[at + "bearer".len()..];
        while let Some((name, value)) = rest.split_once('=') {
            let name = name.trim_matches([' ', ',', '\t']);
            // The next scheme begins with a word of its own.
            if name.contains(' ') {
                break;
            }
            let value = value.trim_start();
            let (text, after) = match value.strip_prefix('"') {
                Some(quoted) => {
                    let mut escaped = false;
                    let end = quoted.find(|letter| {
                        let ends = letter == '"' && !escaped;
                        escaped = letter == '\\' && !escaped;
                        ends
                    });
                    let (text, after) = quoted.split_at(end.unwrap_or(quoted.len()));
                    (text.replace('\\', ""), after.get(1..).unwrap_or_default())
                }
                None => {
                    let (text, after) = value.split_at(value.find([' ', ',']).unwrap_or(value.len()));
                    (text.to_string(), after)
                }
            };
            let field = match name.to_ascii_lowercase().as_str() {
                "resource_metadata" => &mut said.metadata,
                "scope" => &mut said.scope,
                "error" => &mut said.error,
                _ => &mut None,
            };
            field.get_or_insert(text);
            rest = after;
        }
    }
    said
}

/// What a server says of itself: its name, where one signs in for it, and what to ask for.
fn resource(target: &Uri, document: &Value) -> Result<(String, String, Option<String>)> {
    let name = document["resource"].as_str().unwrap_or_default();
    let uri = sealed(name, "What the server calls itself")?;
    let base = uri.path().trim_end_matches('/');
    let within = target.path().strip_prefix(base).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    if origin(&uri) != origin(target) || !within {
        refuse!("The server describes {name}, which is another one.");
    }
    let Some(issuer) = strings(&document["authorization_servers"]).into_iter().flatten().next() else {
        refuse!("The server does not say where one signs in.");
    };
    let scopes = strings(&document["scopes_supported"]).map(|scopes| scopes.join(" "));
    Ok((name.into(), issuer, scopes.filter(|scopes| !scopes.is_empty())))
}

fn strings(value: &Value) -> Option<Vec<String>> {
    Some(value.as_array()?.iter().filter_map(|one| one.as_str().map(str::to_string)).collect())
}

/// What a desk says of itself, which has to be the one that was asked for.
fn desk(issuer: &str, is_old: bool, document: &Value) -> Result<Desk> {
    let named = document["issuer"].as_str().unwrap_or_default();
    // An address without a path is the same with and without its last slash.
    let bare = |issuer: &str| issuer.parse::<Uri>().is_ok_and(|uri| uri.path() == "/" && uri.query().is_none());
    let is_near =
        (is_old || bare(issuer) && bare(named)) && named.trim_end_matches('/') == issuer.trim_end_matches('/');
    if named != issuer && !is_near {
        refuse!("Where one signs in is not {issuer}, whatever the server says.");
    }
    if !strings(&document["code_challenge_methods_supported"]).is_some_and(|all| all.iter().any(|one| one == "S256")) {
        refuse!("{issuer} does not protect a sign-in with PKCE (S256), which Boite wants.");
    }
    let address = |field: &str| -> Result<String> {
        let address = document[field].as_str().unwrap_or_default();
        sealed(address, &format!("The {field} of {issuer}")).map(|_| address.into())
    };
    let maybe = |field: &str| document.get(field).map(|_| address(field)).transpose();
    Ok(Desk {
        issuer: named.into(),
        page: address("authorization_endpoint")?,
        tokens: address("token_endpoint")?,
        register: maybe("registration_endpoint")?,
        revoke: maybe("revocation_endpoint")?,
        methods: strings(&document["token_endpoint_auth_methods_supported"]),
        scopes: strings(&document["scopes_supported"]).unwrap_or_default(),
        signs: document["authorization_response_iss_parameter_supported"] == true,
    })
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
    fn a_refusal_says_where_to_sign_in() {
        let said = |metadata: &str, scope: &str, error: &str| {
            let some = |text: &str| Some(text.to_string()).filter(|text| !text.is_empty());
            Challenge { metadata: some(metadata), scope: some(scope), error: some(error) }
        };
        let cases = [
            ("Bearer", said("", "", "")),
            (
                r#"Bearer resource_metadata="https://a.example/x", scope="read write""#,
                said("https://a.example/x", "read write", ""),
            ),
            (
                r#"Basic realm="a", bearer error=insufficient_scope, scope="a\"b""#,
                said("", "a\"b", "insufficient_scope"),
            ),
            (r#"Bearer scope="one", Basic scope="two""#, said("", "one", "")),
            (r#"Basic realm="Bearer scope=no""#, said("", "", "")),
            (r#"Bearer scope="open"#, said("", "open", "")),
        ];
        for (header, wanted) in cases {
            let headers = HeaderMap::from_iter([(WWW_AUTHENTICATE, header.parse().unwrap())]);
            assert_eq!(challenge(&headers), wanted, "{header}");
        }
    }

    #[test]
    fn only_the_server_that_was_asked_is_believed() {
        let target = "https://a.example/team/mcp".parse::<Uri>().unwrap();
        let cases = [
            ("https://a.example/team/mcp", true),
            ("https://a.example/team", true),
            ("https://a.example/", true),
            ("https://a.example/te", false),
            ("https://b.example/team/mcp", false),
            ("http://a.example/team/mcp", false),
        ];
        for (name, good) in cases {
            let document = json!({ "resource": name, "authorization_servers": ["https://in.example"] });
            assert_eq!(resource(&target, &document).is_ok(), good, "{name}");
        }
        assert_eq!(
            well_known(&target, "x"),
            ["https://a.example/.well-known/x/team/mcp", "https://a.example/.well-known/x"]
        );
        let cases = [
            ("https://in.example", "https://in.example", false, true),
            ("https://in.example", "https://in.example/", false, true),
            ("https://in.example/a", "https://in.example/a/", false, false),
            ("https://in.example/a", "https://in.example/a/", true, true),
            ("https://in.example", "https://out.example", true, false),
        ];
        for (asked, named, is_old, good) in cases {
            let document = json!({ "issuer": named, "code_challenge_methods_supported": ["S256"],
                "authorization_endpoint": "https://in.example/go", "token_endpoint": "https://in.example/token" });
            assert_eq!(desk(asked, is_old, &document).is_ok(), good, "{asked} {named}");
        }
    }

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
