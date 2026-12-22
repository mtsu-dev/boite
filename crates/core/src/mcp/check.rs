//! What a person may save as a server. A mistake is said with the field it is in.

use crate::{
    error::{Error, Result},
    search,
};
use api::{
    ProjectId,
    mcp::{OAuth, Patch, SaveParams, Scope, Server, Values, Way},
};
use hyper::Uri;

/// Headers that the protocol sets itself.
const RESERVED: [&str; 12] = [
    "accept",
    "connection",
    "content-length",
    "content-type",
    "host",
    "last-event-id",
    "mcp-method",
    "mcp-name",
    "mcp-protocol-version",
    "mcp-session-id",
    "transfer-encoding",
    "upgrade",
];
const RESERVED_STARTS: [&str; 2] = ["mcp-param-", "proxy-"];

fn wrong<T>(field: &str, expected: &str) -> Result<T> {
    Err(Error::Invalid(format!("{field} must be {expected}")))
}

/// The server that this would be, next to the others. `has` says whether it can be given to a project.
pub fn server(asked: SaveParams, others: &[Server], has: impl Fn(ProjectId) -> bool) -> Result<Server> {
    let before = asked.id.as_ref().map(|id| others.iter().find(|server| server.id == *id));
    let Some(before) = before.map_or(Some(None), |found| found.map(Some)) else {
        return wrong("id", "the id of a server that is there");
    };
    let name = text("name", &asked.name, 80)?;
    let slug = slug(&name);
    if slug.is_empty() {
        return wrong("name", "a name with a Latin letter or a digit");
    }
    let id = before.map_or(slug, |before| before.id.clone());
    let same = |other: &Server| other.id == id || other.name.to_lowercase() == name.to_lowercase();
    if others.iter().any(|other| before.is_none_or(|before| before.id != other.id) && same(other)) {
        return wrong("name", "one that no other server has");
    }
    let Some(enabled) = asked.enabled.or(before.map(|before| before.enabled)) else {
        return wrong("enabled", "true or false");
    };
    let mut project_ids = asked.project_ids;
    project_ids.sort_unstable();
    project_ids.dedup();
    match asked.scope {
        Scope::Global if !project_ids.is_empty() => return wrong("projectIds", "empty for a global server"),
        Scope::Projects if project_ids.is_empty() || !project_ids.iter().all(|id| has(*id)) => {
            return wrong("projectIds", "one or more projects that are not archived");
        }
        _ => {}
    }
    let is_program = matches!(asked.way, Way::Stdio { .. });
    values("env", &asked.env, &asked.secret_env, is_variable)?;
    values("headers", &asked.headers, &asked.secret_headers, is_header)?;
    let way = match asked.way {
        Way::Stdio { command, args } => {
            if args.len() > 128 || args.iter().any(|arg| !is_text(arg, 8192)) {
                return wrong("args", "up to 128 arguments of up to 8192 characters each");
            }
            Way::Stdio { command: text("command", &command, 4096)?, args }
        }
        Way::Http { url, oauth } => Way::Http { url: address(&url)?, oauth: oauth.map(sign_in).transpose()? },
    };
    let secret_env_keys = keys(before.map_or(&[], |before| &before.secret_env_keys), &asked.secret_env, str::to_string);
    // A key is for the server it was given for.
    let stays = before.is_some_and(|before| origin(&before.way) == origin(&way));
    let saved: &[_] = before.filter(|_| stays).map_or(&[], |before| &before.secret_header_keys);
    let secret_header_keys = keys(saved, &asked.secret_headers, str::to_lowercase);
    let server = Server {
        id,
        name,
        way,
        enabled,
        scope: asked.scope,
        project_ids,
        env_keys: asked.env.keys().cloned().collect(),
        header_keys: asked.headers.keys().cloned().collect(),
        env: asked.env,
        headers: asked.headers,
        secret_env_keys,
        secret_header_keys,
        agents: before.map(|before| before.agents.clone()).unwrap_or_default(),
    };
    if is_program && !(server.header_keys.is_empty() && server.secret_header_keys.is_empty()) {
        return wrong("headers", "empty for a program");
    }
    if !is_program && !(server.env_keys.is_empty() && server.secret_env_keys.is_empty()) {
        return wrong("env", "empty for an address");
    }
    if server.env_keys.iter().any(|key| server.secret_env_keys.contains(key)) {
        return wrong("env", "without the names that secretEnv has");
    }
    let is_secret = |key: &str| server.secret_header_keys.iter().any(|other| other.eq_ignore_ascii_case(key));
    if server.header_keys.iter().any(|key| is_secret(key)) {
        return wrong("headers", "without the names that secretHeaders has");
    }
    if server.header_keys.iter().any(|key| ["authorization", "cookie", "x-api-key"].contains(&&*key.to_lowercase())) {
        return wrong("headers", "without Authorization, Cookie and X-API-Key, which go in secretHeaders");
    }
    if let Way::Http { url, oauth } = &server.way {
        if !(is_sealed(url) || server.secret_header_keys.is_empty() && oauth.is_none()) {
            return wrong("url", "an HTTPS address, or one of this machine, for a server that gets a key");
        }
        if oauth.is_some() && is_secret("authorization") {
            return wrong("secretHeaders", "without Authorization for a server where you sign in");
        }
    }
    Ok(server)
}

/// The names that are kept once some are given or taken away. `same` makes two of them alike.
fn keys(saved: &[String], patch: &Patch, same: fn(&str) -> String) -> Vec<String> {
    let stays = |key: &&String| !patch.keys().any(|other| same(other) == same(key));
    let given = patch.iter().filter(|(_, value)| value.is_some()).map(|(key, _)| key);
    saved.iter().filter(stays).chain(given).cloned().collect()
}

fn values(field: &str, open: &Values, secret: &Patch, is_name: fn(&str) -> bool) -> Result<()> {
    let secret = secret.iter().filter_map(|(key, value)| Some((key, value.as_ref()?)));
    for (key, value) in open.iter().chain(secret) {
        if !is_name(key) {
            return wrong(field, &format!("made of names that a server may be given, which {key:?} is not"));
        }
        if !is_text(value, 8192) || field == "headers" && !value.is_ascii() {
            return wrong(&format!("{field}.{key}"), "up to 8192 characters, all of them on one line");
        }
    }
    if open.len() > 64 { wrong(field, "64 values at most") } else { Ok(()) }
}

fn is_variable(name: &str) -> bool {
    let is_letter = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (1..=128).contains(&name.len())
        && name.chars().all(is_letter)
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.to_uppercase().starts_with("BOITE_")
}

fn is_header(name: &str) -> bool {
    let name = name.to_lowercase();
    name.len() <= 128
        && hyper::header::HeaderName::from_bytes(name.as_bytes()).is_ok()
        && !RESERVED.contains(&&*name)
        && !RESERVED_STARTS.iter().any(|start| name.starts_with(start))
}

fn is_text(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.contains(char::is_control)
}

fn text(field: &str, text: &str, most: usize) -> Result<String> {
    if !is_text(text, most) || text.trim().is_empty() {
        return wrong(field, &format!("a text of one line, of up to {most} characters"));
    }
    Ok(text.trim().into())
}

fn sign_in(OAuth { client_id, scope }: OAuth) -> Result<OAuth> {
    let words = |scope: String| scope.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(OAuth {
        client_id: client_id.map(|id| text("oauth.clientId", &id, 512)).transpose()?,
        scope: scope.map(|scope| text("oauth.scope", &scope, 1024).map(words)).transpose()?,
    })
}

fn slug(name: &str) -> String {
    let name: String = search::plain(name).collect();
    let words = name.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-")
}

/// An address as every client writes it.
fn address(url: &str) -> Result<String> {
    let expected = "an address that starts with https:// or http://, without a login or a fragment";
    let url = text("url", url, 4096)?;
    let Ok(uri) = url.parse::<Uri>() else { return wrong("url", expected) };
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else { return wrong("url", expected) };
    if !["http", "https"].contains(&scheme) || authority.as_str().contains('@') || url.contains('#') {
        return wrong("url", expected);
    }
    let path = uri.path_and_query().map_or("/", |path| path.as_str());
    Ok(format!("{scheme}://{}{path}", authority.as_str().to_lowercase()))
}

/// Whom a key goes to.
pub fn origin(way: &Way) -> Option<(String, String, u16)> {
    let Way::Http { url, .. } = way else { return None };
    let uri = url.parse::<Uri>().ok()?;
    let usual = if uri.scheme_str() == Some("http") { 80 } else { 443 };
    Some((uri.scheme_str()?.into(), uri.host()?.into(), uri.port_u16().unwrap_or(usual)))
}

/// Whether nobody reads along on the way there.
pub fn is_sealed(url: &str) -> bool {
    let here = |uri: Uri| uri.host().is_some_and(|host| crate::server::LOOPBACK.contains(&host));
    url.starts_with("https://") || url.parse().is_ok_and(here)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn saved(change: Value, others: &[Server]) -> Result<Server, String> {
        let mut asked = json!({ "name": "One", "transport": "stdio", "command": "one", "args": [], "enabled": true,
            "scope": "global", "projectIds": [] });
        asked.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        server(serde_json::from_value(asked).unwrap(), others, |_| true).map_err(|error| error.problem().message)
    }

    #[test]
    fn a_mistake_is_said_with_its_field() {
        let http = |more: Value| {
            let mut server = json!({ "transport": "http", "url": "https://a.test/mcp" });
            server.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            server
        };
        let one = saved(json!({}), &[]).unwrap();
        let cases = [
            (json!({}), None),
            (json!({ "name": "Café 2" }), None),
            (json!({ "name": "   " }), Some("name")),
            (json!({ "name": "日本" }), Some("name")),
            (json!({ "id": "two" }), Some("id")),
            (json!({ "scope": "projects" }), Some("projectIds")),
            (json!({ "command": "a\nb" }), Some("command")),
            (json!({ "env": { "BOITE_AGENT_TOKEN": "x" } }), Some("env")),
            (json!({ "env": { "1A": "x" } }), Some("env")),
            (json!({ "env": { "A": "x" }, "secretEnv": { "A": "y" } }), Some("env")),
            (json!({ "headers": { "X-One": "x" } }), Some("headers")),
            (http(json!({})), None),
            (http(json!({ "env": { "A": "x" } })), Some("env")),
            (http(json!({ "url": "ftp://a.test" })), Some("url")),
            (http(json!({ "url": "https://me:key@a.test" })), Some("url")),
            (http(json!({ "headers": { "Authorization": "x" } })), Some("headers")),
            (http(json!({ "headers": { "Mcp-Session-Id": "x" } })), Some("headers")),
            (http(json!({ "secretHeaders": { "Authorization": "x" } })), None),
            (http(json!({ "url": "http://a.test", "secretHeaders": { "X-Key": "x" } })), Some("url")),
            (http(json!({ "url": "http://127.0.0.1:9/mcp", "secretHeaders": { "X-Key": "x" } })), None),
            (http(json!({ "secretHeaders": { "Authorization": "x" }, "oauth": {} })), Some("secretHeaders")),
        ];
        for (change, field) in cases {
            let said = saved(change.clone(), &[]).err();
            let named = said.as_ref().and_then(|said| said.split_once(" must be ")).map(|(field, _)| field);
            assert_eq!(named, field, "{change}: {said:?}");
        }
        assert_eq!(saved(json!({ "name": "Café 2" }), &[]).unwrap().id, "cafe-2");
        assert!(saved(json!({ "name": "ONE" }), &[one]).unwrap_err().starts_with("name"));
    }

    #[test]
    fn a_key_stays_until_the_address_is_another_one() {
        let headers = json!({ "Authorization": "Bearer key", "X-Two": "two" });
        let first = json!({ "transport": "http", "url": "https://a.test", "secretHeaders": headers });
        let first = saved(first, &[]).unwrap();
        assert!(matches!(&first.way, Way::Http { url, .. } if url == "https://a.test/"));
        let keys = |url: &str, secrets: Value| {
            let change = json!({ "id": "one", "transport": "http", "url": url, "secretHeaders": secrets });
            saved(change, std::slice::from_ref(&first)).unwrap().secret_header_keys
        };
        assert_eq!(keys("https://a.test/other", json!({})), ["Authorization", "X-Two"]);
        assert_eq!(keys("https://a.test:443/", json!({ "x-two": null })), ["Authorization"]);
        assert_eq!(keys("https://b.test/", json!({ "X-Two": "new" })), ["X-Two"]);
        assert!(keys("http://a.test/", json!({})).is_empty());
    }
}
