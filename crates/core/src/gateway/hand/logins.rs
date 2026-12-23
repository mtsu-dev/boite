//! What this machine holds that Douane can take: the file of an agent as it is, and the keys of OpenCode one by one.

use crate::{App, accounts, error::Result, store::Db};
use api::{
    accounts::Account,
    gateway::{Item, ItemKind, Reason, Source},
};
use serde_json::{Map, Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const COPILOT: &str = "github-copilot";
const GO: &str = "opencode-go";
const OPENCODE: &str = "opencode/auth.json";
/// The agents whose own file Douane takes as it is, and what it calls each.
pub const LOGINS: [(&str, &str); 3] = [("claude", "claude"), ("codex", "codex"), ("grok", "xai")];
/// The packages of OpenCode that speak as OpenAI does.
const CHAT: [&str; 3] = ["@ai-sdk/openai-compatible", "@openrouter/ai-sdk-provider", "@ai-sdk/openai"];
/// What Douane calls its own providers: no other one is reached by such a name.
const TAKEN: [&str; 21] = [
    "codex",
    "chatgpt",
    "claude",
    "anthropic",
    "gemini",
    "gemini-cli",
    "antigravity",
    "qwen",
    "kimi",
    "kimi-ai",
    "xai",
    "grok",
    "opencode_go",
    "opencode-go",
    "opencode",
    "copilot",
    "github-copilot",
    "github_copilot",
    "openai",
    "openai_compatible",
    "openai-compatible",
];

/// One that is there, and what Douane receives when it can move.
pub struct Login {
    pub item: Item,
    pub identity: Option<String>,
    pub content: Option<Value>,
}

/// None for a file that is not there.
fn json_of(file: &Path) -> Option<Result<Map<String, Value>, Reason>> {
    let text = fs::read(file).ok()?;
    Some(serde_json::from_slice(&text).map_err(|_| Reason::Unreadable))
}

/// Where Douane serves the key of a provider of OpenCode, by the name OpenCode has for it.
fn route(provider: &str) -> Option<String> {
    if provider == "opencode" {
        return Some("zen".into());
    }
    let mut route = String::new();
    for letter in provider.to_lowercase().chars() {
        match letter {
            'a'..='z' | '0'..='9' => route.push(letter),
            '_' | '-' if !route.is_empty() => route.push(letter),
            '_' | '-' => {}
            _ if !route.is_empty() && !route.ends_with('-') => route.push('-'),
            _ => {}
        }
    }
    route.truncate(32);
    let route = route.trim_end_matches(['-', '_']);
    match route {
        "" => None,
        name if TAKEN.contains(&name) => Some(format!("{}-api", &name[..name.len().min(28)])),
        name => Some(name.into()),
    }
}

/// All that is there, in the order of the accounts.
pub fn logins(app: &App, db: &Db) -> Result<Vec<Login>> {
    let mut found = vec![];
    let mut catalog = None;
    for account in db.rows::<Account>("ORDER BY rowid", [])? {
        let provider = &*account.provider_id;
        let is_whole = LOGINS.iter().any(|(id, _)| *id == provider);
        if !is_whole && provider != "opencode" {
            continue;
        }
        // OpenCode has several folders of its own, and its logins are in one of them.
        let own = accounts::share::homes(&*app.providers.get(provider)?);
        let home = match own.into_iter().find(|home| home.join(OPENCODE).exists()) {
            Some(folder) if !is_whole && account.isolation_dir.is_none() => folder,
            _ => accounts::home(app, &account)?,
        };
        if is_whole {
            let file = accounts::session_file(&*app.providers.get(provider)?).map(|file| home.join(file));
            found.push(whole(&account, file.and_then(|file| json_of(&file))));
        } else if let Some(read) = json_of(&home.join(OPENCODE)) {
            let catalog = catalog.get_or_insert_with(|| {
                let own = env::var_os("XDG_CACHE_HOME").filter(|own| !own.is_empty()).map(PathBuf::from);
                let cache = own.or_else(|| env::home_dir().map(|home| home.join(".cache"))).unwrap_or_default();
                json_of(&cache.join("opencode/models.json")).and_then(Result::ok).unwrap_or_default()
            });
            match read {
                Ok(all) => found.extend(
                    all.iter()
                        .filter(|(_, one)| one.is_object())
                        .map(|(id, one)| of_opencode(&account, id, one, &catalog.get(id).cloned().unwrap_or_default())),
                ),
                Err(why) => found.push(whole(&account, Some(Err(why)))),
            }
        }
    }
    Ok(found)
}

fn item(account: &Account, name: &str, kind: ItemKind, reason: Option<Reason>) -> Item {
    Item {
        id: format!("{}:{name}", account.id),
        account_id: account.id,
        provider_id: account.provider_id.clone(),
        kind,
        source: None,
        route: None,
        base_url: None,
        movable: reason.is_none(),
        reason,
    }
}

fn whole(account: &Account, read: Option<Result<Map<String, Value>, Reason>>) -> Login {
    let (content, reason) = match read {
        Some(Ok(content)) => (Some(Value::Object(content)), None),
        Some(Err(why)) => (None, Some(why)),
        None => (None, Some(Reason::SignedOut)),
    };
    Login { item: item(account, "login", ItemKind::Login, reason), identity: account.identity.clone(), content }
}

/// A sign-in or a key that OpenCode has, with what its list of providers says of it.
fn of_opencode(account: &Account, id: &str, one: &Value, listed: &Value) -> Login {
    let name = listed["name"].as_str().filter(|name| !name.is_empty()).unwrap_or(id).chars().take(120).collect();
    let source = Some(Source { id: id.into(), name });
    let make = |name: &str, kind, reason, content| {
        let item = Item { source: source.clone(), ..item(account, name, kind, reason) };
        Login { item, identity: None, content }
    };
    if id == COPILOT && one["type"] == "oauth" {
        return make("copilot", ItemKind::Copilot, None, Some(json!({ COPILOT: one })));
    }
    let name = format!("key:{id}");
    let Some(key) = one["key"].as_str().filter(|key| one["type"] == "api" && !key.is_empty()) else {
        return make(&name, ItemKind::Endpoint, Some(Reason::OtherSignIn), None);
    };
    if id == GO {
        return make(&name, ItemKind::OpencodeGo, None, Some(json!({ "type": "opencode_go", "api_key": key })));
    }
    let is_address = |api: &&str| {
        let start = api.to_ascii_lowercase();
        (start.starts_with("https://") || start.starts_with("http://")) && !api.contains([' ', '?', '#', '\n', '\t'])
    };
    let api = listed["api"].as_str().filter(is_address).map(|api| api.trim_end_matches('/').to_string());
    let route = route(id);
    let reason = match &listed["npm"] {
        _ if api.is_none() || route.is_none() => Some(Reason::NoAddress),
        Value::String(package) if !CHAT.contains(&&**package) => Some(Reason::OtherApi),
        _ => None,
    };
    let content = json!({
        "type": "openai_compatible", "name": source.as_ref().map(|source| &source.name), "route": route,
        "base_url": api, "api_key": key, "dialect": "chat",
    });
    let mut login = make(&name, ItemKind::Endpoint, reason, reason.is_none().then_some(content));
    (login.item.route, login.item.base_url) = (route, api);
    login
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_is_the_name_of_the_provider_unless_douane_has_it() {
        let cases = [
            ("opencode", Some("zen")),
            ("DeepSeek", Some("deepseek")),
            ("anthropic", Some("anthropic-api")),
            ("302 ai!", Some("302-ai")),
            ("--", None),
            ("_x", Some("x")),
        ];
        for (name, expected) in cases {
            assert_eq!(route(name).as_deref(), expected, "{name}");
        }
    }
}
