//! Where one signs in at an MCP server, which it says when it refuses, or in a document at an address everybody knows.

use super::check::is_sealed;
use crate::{
    error::{Result, refuse},
    update, web,
};
use hyper::{
    HeaderMap, Request, Uri,
    header::{ACCEPT, CONTENT_TYPE, WWW_AUTHENTICATE},
};
use serde_json::{Value, json};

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
pub fn sealed(address: &str, what: &str) -> Result<Uri> {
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
pub fn desk(issuer: &str, is_old: bool, document: &Value) -> Result<Desk> {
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
}
