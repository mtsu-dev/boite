//! What a person may save as a server. A mistake is said with the field it is in, in the order the form has them.

use crate::{
    error::{Error, Result},
    search,
    words::line,
};
use api::{
    ProjectId,
    mcp::{OAuth, Patch, SaveParams, Scope, Server, Transport, Values, Way},
};
use hyper::Uri;
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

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
/// Headers that open something, whatever is in them.
const OPENS: [&str; 3] = ["authorization", "cookie", "x-api-key"];
/// The most names in a map, and the longest value.
const MOST: usize = 64;
const LONGEST: usize = 8192;

fn wrong<T>(field: &str, expected: &str) -> Result<T> {
    Err(Error::Invalid(format!("{field} must be {expected}")))
}

/// The server that this would be, next to the others. `has` says whether it can be given to a project.
pub fn server(asked: SaveParams, others: &[Server], has: impl Fn(ProjectId) -> bool) -> Result<Server> {
    let before = asked.id.as_ref().map(|id| others.iter().find(|server| server.id == *id));
    let Some(before) = before.map_or(Some(None), |found| found.map(Some)) else {
        return wrong("id", "an installed MCP server id");
    };
    let name = text("name", &asked.name, 80)?.nfc().collect::<String>();
    let slug = slug(&name);
    if slug.is_empty() {
        return wrong("name", "a name containing a Latin letter or digit");
    }
    let id = before.map_or(slug, |before| before.id.clone());
    let same = |other: &Server| other.id == id || other.name.to_lowercase() == name.to_lowercase();
    if others.iter().any(|other| before.is_none_or(|before| before.id != other.id) && same(other)) {
        return wrong("name", "a unique server name and slug");
    }
    let Some(enabled) = asked.enabled.or(before.map(|before| before.enabled)) else {
        return wrong("enabled", "a boolean");
    };
    let project_ids = projects(asked.scope, &asked.project_ids, has)?;
    names("secretEnv", asked.secret_env.keys(), &VARIABLES)?;
    secrets("secretEnv", &asked.secret_env, &VARIABLES)?;
    names("secretHeaders", asked.secret_headers.keys(), &HEADERS)?;
    secrets("secretHeaders", &asked.secret_headers, &HEADERS)?;
    values("env", &asked.env, &VARIABLES)?;
    values("headers", &asked.headers, &HEADERS)?;
    let way = match asked.transport {
        Transport::Http => address(asked.url.as_deref().unwrap_or_default())?,
        // What it runs is looked at last.
        Transport::Stdio => String::new(),
    };
    let secret_env_keys = kept(before.map_or(&[], |before| &before.secret_env_keys), &asked.secret_env, VARIABLES.same);
    // A key is for the server it was given for.
    let moved = asked.transport == Transport::Http && before.is_none_or(|before| origin(&before.way) != place(&way));
    let saved: &[_] = before.filter(|_| !moved).map_or(&[], |before| &before.secret_header_keys);
    let secret_header_keys = kept(saved, &asked.secret_headers, HEADERS.same);
    let meets = |open: &Values, secret: &[String], same: fn(&str) -> String| {
        open.keys().any(|key| secret.iter().any(|other| same(other) == same(key)))
    };
    if meets(&asked.env, &secret_env_keys, VARIABLES.same) {
        return wrong("env", "keys distinct from secretEnv");
    }
    if meets(&asked.headers, &secret_header_keys, HEADERS.same) {
        return wrong("headers", "keys distinct from secretHeaders");
    }
    if asked.headers.keys().any(|key| OPENS.contains(&&*key.to_lowercase())) {
        return wrong("headers", "Authorization, Cookie and X-API-Key in secretHeaders");
    }
    let way = match asked.transport {
        Transport::Stdio => {
            if !(asked.headers.is_empty() && secret_header_keys.is_empty() && asked.url.is_none()) {
                return wrong("headers", "empty for stdio");
            }
            if asked.oauth.is_some() {
                return wrong("oauth", "absent for stdio: only an HTTP server signs in");
            }
            program(asked.command.as_deref().unwrap_or_default(), asked.args)?
        }
        Transport::Http => {
            if !(asked.env.is_empty() && secret_env_keys.is_empty() && asked.command.is_none() && asked.args.is_none())
            {
                return wrong("env", "empty for HTTP");
            }
            site(way, asked.oauth, &secret_header_keys)?
        }
    };
    Ok(Server {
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
    })
}

fn projects(scope: Scope, asked: &[String], has: impl Fn(ProjectId) -> bool) -> Result<Vec<ProjectId>> {
    let ids = asked.iter().filter_map(|id| id.parse().ok()).filter(|id| has(*id)).collect::<Vec<_>>();
    let is_once = ids.iter().collect::<BTreeSet<_>>().len() == asked.len();
    match scope {
        Scope::Global if !asked.is_empty() => wrong("projectIds", "empty for global scope"),
        Scope::Projects if asked.is_empty() || !is_once => wrong("projectIds", "distinct active project ids"),
        _ => Ok(ids),
    }
}

fn program(command: &str, args: Option<Vec<String>>) -> Result<Way> {
    let command = text("command", command, 4096)?;
    let Some(args) = args.filter(|args| args.len() <= 128) else {
        return wrong("args", "an array of up to 128 arguments");
    };
    for (place, arg) in args.iter().enumerate() {
        any_text(&format!("args[{place}]"), arg, LONGEST)?;
    }
    Ok(Way::Stdio { command, args })
}

fn site(url: String, oauth: Option<OAuth>, secrets: &[String]) -> Result<Way> {
    if !secrets.is_empty() && !is_sealed(&url) {
        return wrong("url", "HTTPS or loopback HTTP when using secret headers");
    }
    let sign_in = |OAuth { client_id, scope }| {
        Ok::<_, Error>(OAuth {
            client_id: client_id.map(|id| text("oauth.clientId", &id, 512)).transpose()?,
            scope: scope.map(|scope| text("oauth.scope", &scope, 1024).map(|scope| line(&scope))).transpose()?,
        })
    };
    let oauth = oauth.map(sign_in).transpose()?;
    if oauth.is_some() && !is_sealed(&url) {
        return wrong("url", "HTTPS or loopback HTTP when signing in with OAuth");
    }
    if oauth.is_some() && secrets.iter().any(|key| key.eq_ignore_ascii_case("authorization")) {
        return wrong("secretHeaders", "no Authorization header when the server signs in with OAuth");
    }
    Ok(Way::Http { url, oauth })
}

/// The names that are kept once some are given or taken away.
fn kept(saved: &[String], patch: &Patch, same: fn(&str) -> String) -> Vec<String> {
    let stays = |key: &&String| !patch.keys().any(|other| same(other) == same(key));
    let given = patch.iter().filter(|(_, value)| value.is_some()).map(|(key, _)| key);
    saved.iter().filter(stays).chain(given).cloned().collect()
}

/// What the names of a map stand for.
struct Names {
    what: &'static str,
    is_name: fn(&str) -> bool,
    /// What makes two of them the same.
    same: fn(&str) -> String,
}

const VARIABLES: Names = Names { what: "environment variable", is_name: is_variable, same: variable };
const HEADERS: Names = Names { what: "HTTP header", is_name: is_header, same: str::to_lowercase };

/// Windows does not tell `Path` from `PATH`.
pub fn variable(name: &str) -> String {
    if cfg!(windows) { name.to_uppercase() } else { name.into() }
}

fn names<'a>(field: &str, keys: impl ExactSizeIterator<Item = &'a String>, names: &Names) -> Result<()> {
    let (count, mut seen) = (keys.len(), BTreeSet::new());
    if count > MOST {
        return wrong(field, "a map with at most 64 keys");
    }
    for key in keys {
        if !(names.is_name)(key) || !seen.insert((names.same)(key)) {
            return wrong(field, &format!("distinct, valid {} names outside Boite’s reserved keys", names.what));
        }
    }
    Ok(())
}

fn values(field: &str, values: &Values, kind: &Names) -> Result<()> {
    names(field, values.keys(), kind)?;
    for (key, value) in values {
        any_text(&format!("{field}.{key}"), value, LONGEST)?;
        printable(field, key, value, kind)?;
    }
    Ok(())
}

fn secrets(field: &str, values: &Patch, kind: &Names) -> Result<()> {
    for (key, value) in values.iter().filter_map(|(key, value)| Some((key, value.as_ref()?))) {
        text(&format!("{field}.{key}"), value, LONGEST)?;
        printable(field, key, value, kind)?;
    }
    Ok(())
}

fn printable(field: &str, key: &str, value: &str, kind: &Names) -> Result<()> {
    if kind.what == HEADERS.what && !value.chars().all(|letter| (' '..='~').contains(&letter)) {
        return wrong(&format!("{field}.{key}"), "a printable ASCII HTTP header value");
    }
    Ok(())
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

/// One line that says something, without the spaces around it.
fn text(field: &str, text: &str, most: usize) -> Result<String> {
    if text.trim().is_empty() || !is_line(text, most) {
        let expected = format!("a non-empty Unicode string of up to {most} characters without control characters");
        return wrong(field, &expected);
    }
    Ok(text.trim().into())
}

fn any_text(field: &str, text: &str, most: usize) -> Result<()> {
    if is_line(text, most) {
        return Ok(());
    }
    wrong(field, &format!("a Unicode string of up to {most} characters without control characters"))
}

fn is_line(text: &str, most: usize) -> bool {
    text.encode_utf16().count() <= most && !text.contains(char::is_control)
}

fn slug(name: &str) -> String {
    let name: String = search::plain(name).collect();
    let words = name.split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-")
}

/// An address as every client writes it.
fn address(url: &str) -> Result<String> {
    let url = text("url", url, 4096)?;
    let place = url.parse::<Uri>().ok().and_then(|uri| {
        let scheme = uri.scheme_str()?.to_lowercase();
        let path = uri.path_and_query().map_or("/", |path| path.as_str()).to_string();
        Some((scheme, uri.authority()?.as_str().to_lowercase(), path))
    });
    let Some((scheme, authority, path)) = place else { return wrong("url", "an absolute HTTP or HTTPS URL") };
    let usual = match &*scheme {
        "http" => ":80",
        "https" => ":443",
        _ => "@",
    };
    if usual == "@" || authority.contains('@') || url.contains('#') {
        return wrong("url", "an absolute HTTP or HTTPS URL without credentials or a fragment");
    }
    let authority = authority.strip_suffix(usual).unwrap_or(&authority);
    Ok(format!("{scheme}://{authority}{path}"))
}

/// Whom a key goes to.
pub fn origin(way: &Way) -> Option<(String, String, u16)> {
    let Way::Http { url, .. } = way else { return None };
    place(url)
}

fn place(url: &str) -> Option<(String, String, u16)> {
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
        let asked = asked.as_object_mut().unwrap();
        if change["transport"] == "http" {
            asked.retain(|name, _| !["command", "args"].contains(&name.as_str()));
        }
        asked.extend(change.as_object().unwrap().clone());
        server(serde_json::from_value(asked.clone().into()).unwrap(), others, |_| true)
            .map_err(|error| error.problem().message)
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
